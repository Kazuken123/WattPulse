import { execFile } from 'child_process';
import fs from 'fs';
import type {
  ActiveAlertItem,
  AppSettings,
  AutomationLiveState,
  AutomationLogItem,
  BaselineProfileState,
  BudgetProgressSummary,
  CalibrationRecord,
  DetectedWasteApp,
  LiveSnapshot,
  PowerModeId,
  RawSensorTick,
  WorkloadBucketId,
} from '../src/types/telemetry';
import {
  computeBudgetProgress,
  estimateMonthlyVndForWatts,
  getAlertReminderIntervalMin,
  getPowerModeProfile,
  isAppProtected,
} from '../src/lib/powerModes';
import {
  classifyWorkloadBucket,
  createEmptyBaselineProfile,
  evaluateTickSavings,
  getWorkloadBucketLabel,
  observeBaselineSample,
  observeSetupSample,
  type MitigatedAppDeltaInput,
  type TickSavingsEvaluation,
} from '../src/lib/savingsModel';
import { getDaysInMonth } from '../src/lib/tariff';

export interface NotificationSendOptions {
  alertId?: string;
  severity?: 'warning' | 'critical';
  reminderIntervalMin?: number;
  modeLabel?: string;
}

export interface NotificationDispatcher {
  send: (title: string, body: string, options?: NotificationSendOptions) => void;
}

export class PowerAutomationEngine {
  private readonly sensorExePath: string;
  private readonly notifier: NotificationDispatcher;
  private readonly onModeAutoChanged?: (mode: PowerModeId) => void;

  private activePowerPlan: 'high' | 'balanced' | 'saver' = 'balanced';
  private currentRefreshHz = 60;
  private supportedRefreshRates: number[] = [];

  private gameBoostActive = false;
  private lastHeavyGameTs = 0;
  private manualOverrideUntilTriggerClears = false;

  // Sustained background waste tracking: appKey -> { firstSeenTs, lastWatts, name, exeName, iconBase64 }
  private wasteTrack = new Map<
    string,
    { firstSeenTs: number; lastSeenTs: number; lastWatts: number; name: string; exeName: string; iconBase64?: string }
  >();
  private throttledApps = new Map<string, { baselineWatts: number; name: string }>();
  private frozenApps = new Map<string, { baselineWatts: number; name: string }>();

  // Today savings & AFK waste counters (reset on date roll)
  private statsDateKey = '';
  private estimatedSavedWhToday = 0;
  private afkWasteWhToday = 0;
  private lastTickTs = 0;
  private monitorTurnedOffForIdle = false;
  private sleepTriggeredForIdle = false;
  private expectedMonitorOnWatts = 55;
  private smoothedSavedW = 0;

  // 1-click 12-second real-time A/B baseline calibration state
  private calibrating = false;
  private calibrationPhase: 'none' | 'freedom' | 'setup' = 'none';
  private calibrationStepLabel = '';
  private calibFreedomWatts: number[] = [];
  private calibSetupWatts: number[] = [];
  private calibBucketId: WorkloadBucketId = 'desktop-light';
  private calibAppKey = '';
  private calibAppName = '';
  private calibFreedomHz = 180;
  private calibSetupHz = 60;

  // Active repeating alerts (re-remind every 30m / 20m / 15m / 10m until explicitly dismissed!)
  private activeAlerts = new Map<string, ActiveAlertItem>();
  private dismissedRuntime = new Set<string>();
  private oneShotActionKeys = new Set<string>();
  private recentLogs: AutomationLogItem[] = [];

  constructor(
    sensorExePath: string,
    notifier: NotificationDispatcher,
    onModeAutoChanged?: (mode: PowerModeId) => void
  ) {
    this.sensorExePath = sensorExePath;
    this.notifier = notifier;
    this.onModeAutoChanged = onModeAutoChanged;
  }

  private addLog(kind: AutomationLogItem['kind'], message: string): void {
    this.recentLogs.unshift({ ts: Date.now(), kind, message });
    if (this.recentLogs.length > 20) this.recentLogs.pop();
  }

  private runControl(args: string[]): Promise<{ ok: boolean; affected?: number; hz?: number; error?: string }> {
    return new Promise((resolve) => {
      if (!fs.existsSync(this.sensorExePath)) {
        resolve({ ok: false, error: 'Missing sensor executable' });
        return;
      }
      execFile(
        this.sensorExePath,
        args,
        { windowsHide: true, timeout: 10_000 },
        (err, stdout) => {
          if (err || !stdout) {
            resolve({ ok: false, error: err?.message ?? 'Control failed' });
            return;
          }
          try {
            const line = stdout.trim().split(/\r?\n/).find((l) => l.startsWith('{'));
            resolve(line ? JSON.parse(line) : { ok: false });
          } catch {
            resolve({ ok: false });
          }
        }
      );
    });
  }

  public async applyMode(
    mode: PowerModeId,
    settings: AppSettings,
    reason?: string
  ): Promise<{ ok: boolean; mode: PowerModeId }> {
    const profile = getPowerModeProfile(mode);
    const pa = settings.powerAutomation;

    // Manual mode change immediately cancels active Auto-Boost and suppresses re-boost until workload ends
    if (!reason) {
      if (this.gameBoostActive && mode !== 'freedom') {
        this.manualOverrideUntilTriggerClears = true;
      } else if (mode === 'freedom') {
        this.manualOverrideUntilTriggerClears = false;
      }
      this.gameBoostActive = false;
    }

    // 1. Apply Windows Power Plan
    const planRes = await this.runControl(['--ctl-power-plan', profile.windowsPlan]);
    if (planRes.ok) {
      this.activePowerPlan = profile.windowsPlan;
    }

    // 2. Apply Monitor Refresh Rate (if user allowed it and display supports multiple Hz)
    if (pa.allowRefreshRateSwitch && this.supportedRefreshRates.length > 1) {
      const maxHz = Math.max(...this.supportedRefreshRates);
      const desiredHz = profile.targetRefreshHz === 'max' ? maxHz : profile.targetRefreshHz;
      if (desiredHz !== this.currentRefreshHz) {
        const hzRes = await this.runControl(['--ctl-refresh-rate', String(desiredHz)]);
        if (hzRes.ok && hzRes.hz) {
          this.currentRefreshHz = hzRes.hz;
        }
      }
    }

    // 3. If switching to Freedom, release all frozen/throttled apps immediately!
    if (mode === 'freedom') {
      await this.restoreAllMitigatedApps();
    }

    this.addLog(
      'mode',
      reason
        ? `${reason} → Chế độ ${profile.name} (${profile.windowsPlanLabel}${pa.allowRefreshRateSwitch ? ` · ${this.currentRefreshHz}Hz` : ''})`
        : `Đã chuyển sang chế độ ${profile.name} (${profile.windowsPlanLabel}${pa.allowRefreshRateSwitch ? ` · ${this.currentRefreshHz}Hz` : ''})`
    );
    return { ok: true, mode };
  }

  public async mitigateApp(
    appKey: string,
    action: 'eco' | 'freeze' | 'restore',
    liveWatts = 15,
    appName = appKey
  ): Promise<{ ok: boolean; affected?: number }> {
    const key = appKey.toLowerCase();
    if (action === 'restore') {
      const r1 = this.frozenApps.has(key)
        ? await this.runControl(['--ctl-freeze-app', key, 'resume'])
        : { ok: true, affected: 0 };
      const r2 = this.throttledApps.has(key)
        ? await this.runControl(['--ctl-eco-app', key, 'off'])
        : { ok: true, affected: 0 };
      this.frozenApps.delete(key);
      this.throttledApps.delete(key);
      this.addLog('saver', `Đã khôi phục hiệu năng bình thường cho ${appName}`);
      return { ok: r1.ok || r2.ok, affected: (r1.affected ?? 0) + (r2.affected ?? 0) };
    }

    if (action === 'freeze') {
      const res = await this.runControl(['--ctl-freeze-app', key, 'freeze']);
      if (res.ok) {
        this.frozenApps.set(key, { baselineWatts: Math.max(5, liveWatts), name: appName });
        this.throttledApps.delete(key);
        this.addLog('saver', `Đã tạm đóng băng ${appName} (tiết kiệm ~${liveWatts.toFixed(1)} W)`);
      }
      return res;
    }

    // action === 'eco'
    const res = await this.runControl(['--ctl-eco-app', key, 'on']);
    if (res.ok) {
      this.throttledApps.set(key, { baselineWatts: Math.max(4, liveWatts), name: appName });
      this.addLog('saver', `Đã bật Windows EcoQoS (Efficiency Mode) cho ${appName}`);
    }
    return res;
  }

  public async restoreAllMitigatedApps(): Promise<void> {
    const frozenKeys = Array.from(this.frozenApps.keys());
    const ecoKeys = Array.from(this.throttledApps.keys());
    for (const k of frozenKeys) {
      await this.runControl(['--ctl-freeze-app', k, 'resume']);
    }
    for (const k of ecoKeys) {
      await this.runControl(['--ctl-eco-app', k, 'off']);
    }
    this.frozenApps.clear();
    this.throttledApps.clear();
  }

  public async triggerMonitorOff(): Promise<{ ok: boolean }> {
    const res = await this.runControl(['--ctl-monitor-off']);
    if (res.ok) {
      this.addLog('display', 'Đã tắt màn hình để tiết kiệm điện tức thì (~57 W)');
    }
    return res;
  }

  public dismissAlert(alertId: string): void {
    const cleanId = (alertId || '').trim();
    if (!cleanId) return;
    const prev = this.activeAlerts.get(cleanId);
    this.activeAlerts.delete(cleanId);
    if (cleanId !== 'test-alert') {
      this.dismissedRuntime.add(cleanId);
    }
    this.addLog(
      'budget',
      prev
        ? `Đã Dismiss "${prev.title}" — sẽ không gửi thông báo này nữa`
        : `Đã Dismiss cảnh báo (${cleanId}) — sẽ không gửi lại nữa`
    );
  }

  public restoreDismissedAlerts(): void {
    this.dismissedRuntime.clear();
    this.addLog('budget', 'Đã bật lại toàn bộ các cảnh báo từng Dismiss');
  }

  public sendTestNotification(settings?: AppSettings): { ok: boolean } {
    const nowMs = Date.now();
    const mode: PowerModeId = settings?.powerAutomation?.activeMode ?? 'balanced';
    const intervalMin = getAlertReminderIntervalMin(mode, 'warning');
    const modeLabel = getPowerModeProfile(mode).name;
    const title = 'WattPulse — Thử thông báo (có nút Dismiss)';
    const body = `Bấm "Dismiss (Không nhắc nữa)" để tắt hẳn thông báo này. Nếu không bấm, WattPulse sẽ nhắc lại sau ${intervalMin} phút.`;
    const item: ActiveAlertItem = {
      id: 'test-alert',
      title,
      body,
      severity: 'warning',
      reminderIntervalMin: intervalMin,
      lastSentTs: nowMs,
      nextRemindTs: nowMs + intervalMin * 60_000,
      sendCount: 1,
    };
    this.activeAlerts.set('test-alert', item);
    this.notifier.send(title, body, {
      alertId: 'test-alert',
      severity: 'warning',
      reminderIntervalMin: intervalMin,
      modeLabel,
    });
    return { ok: true };
  }

  /**
   * 1-Click 12-Second Real-Time A/B Calibration on the user's exact current workload/scene
   * (e.g. Desktop or ZZZ Idle Menu): measures 6s in Freedom (max Hz) vs 6s in active saving mode.
   */
  public async runBaselineCalibration(
    settings: AppSettings,
    profile: BaselineProfileState,
    onProfileUpdated?: () => void
  ): Promise<{ ok: boolean; record?: CalibrationRecord; error?: string }> {
    if (this.calibrating) {
      return { ok: false, error: 'Đang đo đối chuẩn, vui lòng chờ hoàn tất...' };
    }
    const origMode = settings.powerAutomation.activeMode;
    const compareMode: PowerModeId = origMode === 'freedom' ? 'eco' : origMode;
    const compareProfile = getPowerModeProfile(compareMode);

    this.calibrating = true;
    this.calibFreedomWatts = [];
    this.calibSetupWatts = [];
    this.calibAppKey = '';
    this.calibAppName = '';

    const waitMs = (ms: number) => new Promise((r) => setTimeout(r, ms));

    try {
      // Phase 1: Measure real unoptimized baseline (Tự do / High Perf / Max Hz) for 6s
      this.calibrationPhase = 'freedom';
      this.calibrationStepLabel = 'Bước 1/2: Đang đo nền không setup (Tự do · Max Hz)...';
      await this.applyMode('freedom', settings, 'Đo đối chuẩn thực tế (Bước 1/2)');
      await waitMs(6000);

      // Phase 2: Measure real saving mode at the exact same scene for 6s
      this.calibrationPhase = 'setup';
      this.calibrationStepLabel = `Bước 2/2: Đang đo chế độ ${compareProfile.name} cùng cảnh...`;
      await this.applyMode(compareMode, settings, 'Đo đối chuẩn thực tế (Bước 2/2)');
      await waitMs(6000);

      // Restore original mode if user started in Freedom
      if (origMode === 'freedom') {
        await this.applyMode('freedom', settings, 'Hoàn tất đo đối chuẩn · Trả về Tự do');
      }

      if (this.calibFreedomWatts.length === 0 || this.calibSetupWatts.length === 0) {
        return { ok: false, error: 'Chưa thu đủ mẫu cảm biến trong lúc đo, hãy thử lại.' };
      }

      const avg = (arr: number[]) => arr.reduce((a, b) => a + b, 0) / arr.length;
      const freedomW = Math.round(avg(this.calibFreedomWatts) * 10) / 10;
      const setupW = Math.round(avg(this.calibSetupWatts) * 10) / 10;
      const savedW = Math.round(Math.max(0, freedomW - setupW) * 10) / 10;

      const record: CalibrationRecord = {
        ts: Date.now(),
        bucketId: this.calibBucketId,
        bucketLabel: getWorkloadBucketLabel(this.calibBucketId),
        appKey: this.calibAppKey || 'desktop',
        appName: this.calibAppName || 'Desktop',
        freedomWatts: freedomW,
        setupWatts: setupW,
        savedWatts: savedW,
        setupMode: compareMode,
        freedomHz: this.calibFreedomHz,
        setupHz: this.calibSetupHz,
      };
      profile.lastCalibration = record;
      onProfileUpdated?.();

      this.addLog(
        'mode',
        `Đối chuẩn thực tế (${record.bucketLabel}): Tự do ${freedomW.toFixed(1)}W vs ${compareProfile.name} ${setupW.toFixed(1)}W → giảm ${savedW.toFixed(1)}W`
      );
      return { ok: true, record };
    } catch (err) {
      return { ok: false, error: err instanceof Error ? err.message : 'Lỗi đo đối chuẩn.' };
    } finally {
      this.calibrating = false;
      this.calibrationPhase = 'none';
      this.calibrationStepLabel = '';
    }
  }

  public processTick(
    raw: RawSensorTick,
    snap: LiveSnapshot,
    settings: AppSettings,
    appIcons: Record<string, string>,
    baselineProfile: BaselineProfileState = createEmptyBaselineProfile()
  ): {
    automation: AutomationLiveState;
    budget: BudgetProgressSummary;
    savingsEval: TickSavingsEvaluation;
    dtSec: number;
    calibrating: boolean;
    calibrationStepLabel?: string;
    baselineMutated: boolean;
  } {
    const now = raw.ts || Date.now();
    const dtSec = this.lastTickTs > 0 ? Math.max(0.2, Math.min(5, (now - this.lastTickTs) / 1000)) : 1.0;
    this.lastTickTs = now;

    // Reset daily accumulators at local midnight
    const d = new Date(now);
    const todayKey = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    if (this.statsDateKey !== todayKey) {
      this.statsDateKey = todayKey;
      this.estimatedSavedWhToday = 0;
      this.afkWasteWhToday = 0;
    }

    // Sync hardware state observed by C# sensor
    if (raw.activePowerPlan) this.activePowerPlan = raw.activePowerPlan;
    if (raw.currentRefreshHz && raw.currentRefreshHz >= 50) this.currentRefreshHz = raw.currentRefreshHz;
    if (Array.isArray(raw.supportedRefreshRates) && raw.supportedRefreshRates.length > 0) {
      this.supportedRefreshRates = raw.supportedRefreshRates;
    }

    const pa = settings.powerAutomation;
    const baseMode = pa.activeMode;

    // 1. Auto-Game-Boost detection (paused during manual 12s A/B calibration)
    if (!this.calibrating && pa.autoGameBoost && baseMode !== 'freedom') {
      const isHeavyGpuGame =
        (raw.isFullscreenApp && raw.gpuWatts >= 55) ||
        (raw.gpuUtilPct >= 62 && raw.gpuWatts >= 75 && raw.userActive);

      if (isHeavyGpuGame) {
        if (!this.manualOverrideUntilTriggerClears) {
          this.lastHeavyGameTs = now;
          if (!this.gameBoostActive) {
            this.gameBoostActive = true;
            this.applyMode('freedom', settings, 'Phát hiện game / tải GPU nặng').catch(() => {});
          }
        }
      } else {
        this.manualOverrideUntilTriggerClears = false;
        if (this.gameBoostActive && now - this.lastHeavyGameTs > 6_000) {
          this.gameBoostActive = false;
          this.applyMode(baseMode, settings, 'Thoát game · Trả về chế độ tiết kiệm').catch(() => {});
        }
      }
    } else if (this.gameBoostActive && (!pa.autoGameBoost || baseMode === 'freedom')) {
      this.gameBoostActive = false;
      this.manualOverrideUntilTriggerClears = false;
    }

    const effectiveMode: PowerModeId = this.gameBoostActive ? 'freedom' : baseMode;
    const effectiveProfile = getPowerModeProfile(effectiveMode);

    // 2. Auto-resume any mitigated app if user explicitly brought it to foreground!
    const fgKey = (raw.foregroundAppKey || '').toLowerCase();
    if (fgKey && (this.frozenApps.has(fgKey) || this.throttledApps.has(fgKey))) {
      this.mitigateApp(fgKey, 'restore', 0, fgKey).catch(() => {});
    }

    // 3. Background Power Vampire Detection & Automatic Savings
    const thresholdW = effectiveProfile.vampireThresholdW ?? 14;
    const seenNow = new Set<string>();
    const daysInMonth = getDaysInMonth(d.getFullYear(), d.getMonth());
    const dailyHrs = Math.max(4, settings.assumedDailyHoursForForecast || 8);

    for (const app of snap.apps) {
      const key = app.appKey.toLowerCase();
      if (app.isForeground) {
        this.wasteTrack.delete(key);
        continue;
      }
      // Track any background app drawing >= 6W (even in Freedom mode so user still sees waste!)
      if (app.watts >= 6.0 || this.throttledApps.has(key) || this.frozenApps.has(key)) {
        seenNow.add(key);
        const prev = this.wasteTrack.get(key);
        if (!prev) {
          this.wasteTrack.set(key, {
            firstSeenTs: now,
            lastSeenTs: now,
            lastWatts: app.watts,
            name: app.name,
            exeName: app.exeName,
            iconBase64: appIcons[app.appKey] ?? app.iconBase64,
          });
        } else {
          prev.lastSeenTs = now;
          prev.lastWatts = app.watts;
          prev.name = app.name;
          if (!prev.iconBase64 && (appIcons[app.appKey] || app.iconBase64)) {
            prev.iconBase64 = appIcons[app.appKey] ?? app.iconBase64;
          }
        }
      }
    }

    // Include currently frozen apps (whose live watts dropped to ~0W) so user can see & restore them anytime
    for (const [fKey, fInfo] of this.frozenApps.entries()) {
      seenNow.add(fKey);
      if (!this.wasteTrack.has(fKey)) {
        this.wasteTrack.set(fKey, {
          firstSeenTs: now - 30_000,
          lastSeenTs: now,
          lastWatts: 0,
          name: fInfo.name,
          exeName: `${fKey}.exe`,
          iconBase64: appIcons[fKey],
        });
      }
    }

    // Prune vanished apps
    for (const [k, v] of this.wasteTrack.entries()) {
      if (!seenNow.has(k) && now - v.lastSeenTs > 12_000 && !this.frozenApps.has(k)) {
        this.wasteTrack.delete(k);
      }
    }

    const detectedWasteApps: DetectedWasteApp[] = [];
    for (const [k, v] of this.wasteTrack.entries()) {
      const sustainedSec = Math.max(1, Math.round((now - v.firstSeenTs) / 1000));
      const protectedApp = isAppProtected(k, pa.protectedAppKeys);
      const mitigation: 'none' | 'eco' | 'frozen' = this.frozenApps.has(k)
        ? 'frozen'
        : this.throttledApps.has(k)
          ? 'eco'
          : 'none';
      const displayW = mitigation === 'frozen' ? this.frozenApps.get(k)?.baselineWatts ?? v.lastWatts : v.lastWatts;

      detectedWasteApps.push({
        appKey: k,
        name: v.name,
        exeName: v.exeName,
        liveWatts: Math.round(v.lastWatts * 10) / 10,
        monthlyVndImpact: Math.round(
          estimateMonthlyVndForWatts(displayW, dailyHrs, snap.monthKwh, settings, daysInMonth)
        ),
        sustainedSec,
        mitigation,
        isProtected: protectedApp,
        iconBase64: v.iconBase64,
      });

      // Automatic action on unprotected sustained background vampires when Auto-Saver is ON and mode != freedom
      if (
        pa.autoSaverEnabled &&
        effectiveProfile.vampireThresholdW !== null &&
        !protectedApp &&
        mitigation === 'none' &&
        v.lastWatts >= thresholdW &&
        sustainedSec >= 22
      ) {
        // Ultra mode automatically escalates unprotected background vampires to Freeze (0W)
        const chosenAction =
          effectiveMode === 'ultra' || pa.autoSaverAction === 'freeze' ? 'freeze' : 'eco';
        this.mitigateApp(k, chosenAction, v.lastWatts, v.name).catch(() => {});

        if (settings.budget.notifyEnabled && settings.budget.notifyWasteVampire) {
          this.triggerRepeatingAlert({
            id: `vampire:${k}`,
            title: `WattPulse tự tiết kiệm từ ${v.name}`,
            body: `${v.name} chạy nền ăn ${v.lastWatts.toFixed(1)} W. Đã tự ${
              chosenAction === 'freeze' ? 'tạm đóng băng (0 W)' : 'bật Windows Efficiency Mode'
            } để giảm tiền điện.`,
            severity: 'warning',
            nowMs: now,
            settings,
            effectiveMode,
          });
        }
      }
    }

    detectedWasteApps.sort((a, b) => b.monthlyVndImpact - a.monthlyVndImpact);

    // 4. AFK Waste Tracking + Auto Monitor Off + Optional Ultra Sleep
    if (raw.idleSec < 15) {
      this.monitorTurnedOffForIdle = false;
      this.sleepTriggeredForIdle = false;
    } else if (raw.idleSec >= 180 && snap.displayWatts > 5) {
      // User AFK >= 3 minutes while screen is still blazing -> count AFK waste
      this.afkWasteWhToday += (snap.wallWatts * dtSec) / 3600;
    }

    if (
      pa.autoMonitorOffEnabled &&
      effectiveProfile.afkMonitorOffMin !== null &&
      !this.monitorTurnedOffForIdle &&
      !this.gameBoostActive &&
      raw.idleSec >= effectiveProfile.afkMonitorOffMin * 60 &&
      raw.gpuUtilPct < 25
    ) {
      this.monitorTurnedOffForIdle = true;
      this.triggerMonitorOff().catch(() => {});
    }

    if (
      effectiveMode === 'ultra' &&
      pa.autoSleepInUltra &&
      effectiveProfile.afkSleepMin !== null &&
      !this.sleepTriggeredForIdle &&
      raw.idleSec >= effectiveProfile.afkSleepMin * 60 &&
      raw.gpuUtilPct < 15
    ) {
      this.sleepTriggeredForIdle = true;
      this.addLog('display', `AFK quá ${effectiveProfile.afkSleepMin} phút — chuyển máy sang chế độ Sleep`);
      this.runControl(['--ctl-sleep']).catch(() => {});
    }

    // 5. Real Workload-Normalized Counterfactual Savings + Continuous Baseline Learning
    if (!this.monitorTurnedOffForIdle && snap.displayWatts > 5) {
      this.expectedMonitorOnWatts = snap.displayWatts;
    }

    const maxRefreshHz =
      this.supportedRefreshRates.length > 0
        ? Math.max(...this.supportedRefreshRates)
        : Math.max(this.currentRefreshHz, 60);

    const bucketNow = classifyWorkloadBucket({
      cpuUtilPct: raw.cpuUtilPct,
      gpuUtilPct: raw.gpuUtilPct,
      userActive: raw.userActive,
      foregroundAppKey: snap.foregroundAppKey,
    });

    const telemetrySample = {
      wallWatts: snap.wallWatts,
      cpuWatts: snap.cpuWatts,
      gpuWatts: snap.gpuWatts,
      displayWatts: snap.displayWatts,
      cpuUtilPct: raw.cpuUtilPct,
      gpuUtilPct: raw.gpuUtilPct,
      ts: now,
    };

    let baselineMutated = false;

    // Collect calibration A/B samples during 12-second real-time test
    if (this.calibrating) {
      this.calibBucketId = bucketNow;
      const fgApp = snap.apps.find((a) => a.isForeground);
      if (fgApp) {
        this.calibAppKey = fgApp.appKey;
        this.calibAppName = fgApp.name;
      }
      if (this.calibrationPhase === 'freedom') {
        this.calibFreedomWatts.push(snap.wallWatts);
        this.calibFreedomHz = this.currentRefreshHz;
        // Seed 2x weight into baseline profile so a 6s calibration immediately activates empirical counterfactual
        observeBaselineSample(baselineProfile, bucketNow, snap.foregroundAppKey || undefined, telemetrySample);
        observeBaselineSample(baselineProfile, bucketNow, snap.foregroundAppKey || undefined, telemetrySample);
        baselineMutated = true;
      } else if (this.calibrationPhase === 'setup') {
        this.calibSetupWatts.push(snap.wallWatts);
        this.calibSetupHz = this.currentRefreshHz;
        observeSetupSample(baselineProfile, bucketNow, telemetrySample);
        baselineMutated = true;
      }
    } else {
      // Passive continuous learning: whenever user runs unoptimized (Freedom / Game-Boost at max Hz, screen ON, no throttled apps)
      const isCleanBaselineTick =
        effectiveMode === 'freedom' &&
        this.currentRefreshHz >= maxRefreshHz - 5 &&
        !this.monitorTurnedOffForIdle &&
        this.frozenApps.size === 0 &&
        this.throttledApps.size === 0 &&
        snap.displayWatts > 5;

      if (isCleanBaselineTick) {
        observeBaselineSample(baselineProfile, bucketNow, snap.foregroundAppKey || undefined, telemetrySample);
        baselineMutated = true;
      } else if (effectiveMode !== 'freedom' && !this.monitorTurnedOffForIdle && snap.displayWatts > 5) {
        observeSetupSample(baselineProfile, bucketNow, telemetrySample);
        baselineMutated = true;
      }
    }

    // Build real pre-mitigation vs live-watts deltas for currently throttled/frozen background apps
    const liveWattsByApp = new Map(snap.apps.map((a) => [a.appKey.toLowerCase(), a.watts]));
    const mitigatedInputs: MitigatedAppDeltaInput[] = [];
    for (const [fKey, fInfo] of this.frozenApps.entries()) {
      mitigatedInputs.push({
        preWatts: fInfo.baselineWatts,
        liveWatts: liveWattsByApp.get(fKey) ?? 0,
        kind: 'freeze',
      });
    }
    for (const [tKey, tInfo] of this.throttledApps.entries()) {
      mitigatedInputs.push({
        preWatts: tInfo.baselineWatts,
        liveWatts: liveWattsByApp.get(tKey) ?? tInfo.baselineWatts * 0.72,
        kind: 'eco',
      });
    }

    const rawSavingsEval = evaluateTickSavings({
      actualWallWatts: snap.wallWatts,
      cpuWatts: snap.cpuWatts,
      gpuWatts: snap.gpuWatts,
      displayWatts: snap.displayWatts,
      cpuUtilPct: raw.cpuUtilPct,
      gpuUtilPct: raw.gpuUtilPct,
      userActive: raw.userActive,
      foregroundAppKey: snap.foregroundAppKey || undefined,
      psuEfficiency: snap.psuEfficiency,
      effectiveMode: this.calibrating ? 'freedom' : effectiveMode,
      activePowerPlan: this.activePowerPlan,
      currentRefreshHz: this.currentRefreshHz,
      maxRefreshHz,
      monitorOffBySaver: this.monitorTurnedOffForIdle,
      expectedMonitorOnWatts: this.expectedMonitorOnWatts,
      mitigatedApps: mitigatedInputs,
      profile: baselineProfile,
    });

    // Smooth instantaneous savedWatts slightly to avoid noisy HUD jitter while staying 0 in Freedom
    if (rawSavingsEval.savedWattsTotal <= 0.05) {
      this.smoothedSavedW = 0;
    } else if (this.smoothedSavedW <= 0.05) {
      this.smoothedSavedW = rawSavingsEval.savedWattsTotal;
    } else {
      this.smoothedSavedW = this.smoothedSavedW * 0.65 + rawSavingsEval.savedWattsTotal * 0.35;
    }
    const scale =
      rawSavingsEval.savedWattsTotal > 0.05
        ? this.smoothedSavedW / rawSavingsEval.savedWattsTotal
        : 0;
    const savingsEval: TickSavingsEvaluation = {
      ...rawSavingsEval,
      savedWattsTotal: Math.round(this.smoothedSavedW * 10) / 10,
      baselineWallWatts: Math.round((snap.wallWatts + this.smoothedSavedW) * 10) / 10,
      modeAndHzWatts: Math.round(rawSavingsEval.modeAndHzWatts * scale * 10) / 10,
      appMitigationWatts: Math.round(rawSavingsEval.appMitigationWatts * scale * 10) / 10,
      monitorOffWatts: Math.round(rawSavingsEval.monitorOffWatts * scale * 10) / 10,
    };

    this.estimatedSavedWhToday += (savingsEval.savedWattsTotal * dtSec) / 3600;

    // 6. Compute Monthly & Daily Cost/kWh/Time Caps + Fire Deduplicated Windows Notifications
    const budgetSummary = computeBudgetProgress({
      monthSpentKwh: snap.monthKwh,
      monthSpentVnd: snap.monthCostVnd,
      todaySpentKwh: snap.todayKwh,
      todaySpentVnd: snap.todayCostVnd,
      todayActiveSec: snap.todayActiveSec,
      settings,
      now: d,
    });

    this.evaluateBudgetAlerts(budgetSummary, settings, todayKey, now, effectiveMode);

    // Also re-remind any standalone undismissed active alert (e.g. test-alert) when due
    const testItem = this.activeAlerts.get('test-alert');
    if (testItem && settings.budget.notifyEnabled && now >= testItem.nextRemindTs) {
      const intervalMin = getAlertReminderIntervalMin(effectiveMode, 'warning');
      testItem.reminderIntervalMin = intervalMin;
      testItem.lastSentTs = now;
      testItem.nextRemindTs = now + intervalMin * 60_000;
      testItem.sendCount += 1;
      this.notifier.send(testItem.title, testItem.body, {
        alertId: testItem.id,
        severity: testItem.severity,
        reminderIntervalMin: intervalMin,
        modeLabel: getPowerModeProfile(effectiveMode).name,
      });
    }

    const rate = snap.currentRateVndPerKwh || 2500;
    return {
      automation: {
        activeMode: baseMode,
        effectiveMode,
        gameBoostActive: this.gameBoostActive,
        activePowerPlan: this.activePowerPlan,
        currentRefreshHz: this.currentRefreshHz,
        supportedRefreshRates: this.supportedRefreshRates,
        throttledAppKeys: Array.from(this.throttledApps.keys()),
        frozenAppKeys: Array.from(this.frozenApps.keys()),
        detectedWasteApps: detectedWasteApps.slice(0, 8),
        activeAlerts: Array.from(this.activeAlerts.values()),
        estimatedSavedWhToday: Math.round(this.estimatedSavedWhToday * 10) / 10,
        estimatedSavedVndToday: Math.round((this.estimatedSavedWhToday / 1000) * rate),
        afkWasteWhToday: Math.round(this.afkWasteWhToday * 10) / 10,
        afkWasteVndToday: Math.round((this.afkWasteWhToday / 1000) * rate),
        recentLogs: this.recentLogs.slice(0, 10),
      },
      budget: budgetSummary,
      savingsEval,
      dtSec,
      calibrating: this.calibrating,
      calibrationStepLabel: this.calibrationStepLabel || undefined,
      baselineMutated,
    };
  }

  private isAlertDismissed(id: string, settings: AppSettings): boolean {
    if (this.dismissedRuntime.has(id)) return true;
    const persisted = settings.budget.dismissedAlertIds;
    return Array.isArray(persisted) && persisted.includes(id);
  }

  private triggerRepeatingAlert(params: {
    id: string;
    title: string;
    body: string;
    severity: 'warning' | 'critical';
    nowMs: number;
    settings: AppSettings;
    effectiveMode: PowerModeId;
  }): void {
    const { id, title, body, severity, nowMs, settings, effectiveMode } = params;
    if (!settings.budget.notifyEnabled || this.isAlertDismissed(id, settings)) {
      this.activeAlerts.delete(id);
      return;
    }

    const intervalMin = getAlertReminderIntervalMin(effectiveMode, severity);
    const intervalMs = intervalMin * 60_000;
    const modeLabel = getPowerModeProfile(effectiveMode).name;
    const existing = this.activeAlerts.get(id);

    if (existing) {
      existing.title = title;
      existing.body = body;
      existing.severity = severity;
      existing.reminderIntervalMin = intervalMin;
      if (nowMs < existing.nextRemindTs) {
        return;
      }
      existing.lastSentTs = nowMs;
      existing.nextRemindTs = nowMs + intervalMs;
      existing.sendCount += 1;
      this.addLog('budget', `Nhắc lại (${intervalMin}p): ${title}`);
      this.notifier.send(title, body, {
        alertId: id,
        severity,
        reminderIntervalMin: intervalMin,
        modeLabel,
      });
      return;
    }

    const created: ActiveAlertItem = {
      id,
      title,
      body,
      severity,
      reminderIntervalMin: intervalMin,
      lastSentTs: nowMs,
      nextRemindTs: nowMs + intervalMs,
      sendCount: 1,
    };
    this.activeAlerts.set(id, created);
    this.addLog('budget', `${title}: ${body}`);
    this.notifier.send(title, body, {
      alertId: id,
      severity,
      reminderIntervalMin: intervalMin,
      modeLabel,
    });
  }

  private evaluateBudgetAlerts(
    b: BudgetProgressSummary,
    settings: AppSettings,
    todayKey: string,
    nowMs: number,
    effectiveMode: PowerModeId
  ): void {
    const cfg = settings.budget;
    if (!cfg.enabled) return;

    // 1. Daily 80% warning (automatically cleared once upgraded to 100%)
    if (cfg.notifyDaily80 && b.todayPct >= 80 && b.todayPct < 100) {
      this.triggerRepeatingAlert({
        id: 'daily80',
        title: 'Sắp chạm hạn mức điện hôm nay (80%)',
        body: `Hôm nay PC đã dùng ${Math.round(b.todaySpentVnd).toLocaleString('vi-VN')} / ${Math.round(b.dailyCapVnd).toLocaleString('vi-VN')} ₫ (${b.todaySpentKwh.toFixed(2)} / ${b.dailyCapKwh.toFixed(2)} kWh).`,
        severity: 'warning',
        nowMs,
        settings,
        effectiveMode,
      });
    } else {
      this.activeAlerts.delete('daily80');
    }

    // 2. Daily 100% cap reached + optional auto-switch to Eco Mode
    if (b.todayPct >= 100) {
      if (cfg.notifyDaily100) {
        this.triggerRepeatingAlert({
          id: 'daily100',
          title: 'Đã chạm hạn mức điện hôm nay!',
          body: `Hôm nay PC đã đạt ${Math.round(b.todaySpentVnd).toLocaleString('vi-VN')} ₫ (mục tiêu ${Math.round(b.dailyCapVnd).toLocaleString('vi-VN')} ₫/ngày để khớp ngân sách tháng).`,
          severity: 'critical',
          nowMs,
          settings,
          effectiveMode,
        });
      }
      const autoEcoKey = `autoEco:${todayKey}`;
      if (
        cfg.autoEcoOnDailyCap &&
        !this.oneShotActionKeys.has(autoEcoKey) &&
        settings.powerAutomation.activeMode !== 'eco' &&
        settings.powerAutomation.activeMode !== 'ultra'
      ) {
        this.oneShotActionKeys.add(autoEcoKey);
        this.applyMode('eco', settings, 'Chạm 100% hạn mức ngày · Tự chuyển sang Tiết kiệm').catch(() => {});
        this.onModeAutoChanged?.('eco');
      }
    } else {
      this.activeAlerts.delete('daily100');
    }

    // 3. Daily active screen time cap reached
    if (cfg.dailyTimeCapEnabled && cfg.notifyTimeCap && b.todayTimePct >= 100) {
      const hrs = (b.todayActiveSec / 3600).toFixed(1);
      this.triggerRepeatingAlert({
        id: 'time100',
        title: 'Đã đạt giới hạn thời gian dùng PC hôm nay',
        body: `Hôm nay bạn đã bật máy ${hrs} giờ (giới hạn ${cfg.dailyTimeCapHours} giờ/ngày). Cân nhắc bật Chế độ Siêu tiết kiệm hoặc nghỉ ngơi.`,
        severity: 'critical',
        nowMs,
        settings,
        effectiveMode,
      });
    } else {
      this.activeAlerts.delete('time100');
    }

    // 4. Monthly 80% / 100% goal alerts
    if (cfg.notifyMonthlyAndTier) {
      if (b.monthPct >= 80 && b.monthPct < 100) {
        this.triggerRepeatingAlert({
          id: 'month80',
          title: 'Đã dùng 80% mục tiêu tiền điện tháng này',
          body: `Tháng này PC đã tiêu thụ ${Math.round(b.monthSpentVnd).toLocaleString('vi-VN')} / ${Math.round(b.monthlyGoalVnd).toLocaleString('vi-VN')} ₫ (${b.monthSpentKwh.toFixed(1)} kWh).`,
          severity: 'warning',
          nowMs,
          settings,
          effectiveMode,
        });
      } else {
        this.activeAlerts.delete('month80');
      }

      if (b.monthPct >= 100) {
        this.triggerRepeatingAlert({
          id: 'month100',
          title: 'Đã vượt mục tiêu tiền điện tháng này!',
          body: `Tổng tháng này đã đạt ${Math.round(b.monthSpentVnd).toLocaleString('vi-VN')} ₫ (mục tiêu ${Math.round(b.monthlyGoalVnd).toLocaleString('vi-VN')} ₫).`,
          severity: 'critical',
          nowMs,
          settings,
          effectiveMode,
        });
      } else {
        this.activeAlerts.delete('month100');
      }

      // 5. EVN Tier-Jump Warning (within 10 kWh of jumping to a more expensive EVN tier!)
      if (b.kwhToNextTier !== null && b.kwhToNextTier <= 10 && b.nextTierLabel && b.nextTierRateVnd) {
        const tierShort = b.nextTierLabel.split('(')[0].trim();
        this.triggerRepeatingAlert({
          id: `tier:${tierShort}`,
          title: `Sắp nhảy lên ${tierShort} EVN!`,
          body: `Chỉ còn ${b.kwhToNextTier.toFixed(1)} kWh nữa đơn giá sẽ tăng lên ${Math.round(b.nextTierRateVnd).toLocaleString('vi-VN')} ₫/kWh.`,
          severity: 'warning',
          nowMs,
          settings,
          effectiveMode,
        });
      }
    }
  }
}
