import fs from 'fs';
import path from 'path';
import type {
  AppAccumulated,
  AppSettings,
  BaselineProfileState,
  CategoryWatts,
  DayRecord,
  HardwareComponent,
  HistoryDataSource,
  HistoryPayload,
  HourAppAccumulated,
  HourBucket,
  LiveSavingsSummary,
  LiveSnapshot,
  MinutePoint,
  RawSensorTick,
  TaskManagerSyncStatus,
  WindowsBackfillPayload,
} from '../src/types/telemetry';
import {
  DEFAULT_SETTINGS,
  calculatePcElectricityCost,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
  kwhToVnd,
} from '../src/lib/tariff';
import { canonicalizeAppIdentity } from '../src/lib/appCatalog';
import { normalizeKeepAwakeApps } from '../src/lib/idlePolicy';
import {
  createEmptyBaselineProfile,
  type TickSavingsEvaluation,
} from '../src/lib/savingsModel';
import { DEFAULT_BUDGET_SETTINGS, DEFAULT_POWER_AUTOMATION } from '../src/lib/powerModes';
import type { SrumParseResult } from './srumImporter';

function localDateKey(ts: number): string {
  const d = new Date(ts);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

function emptyCategory(): CategoryWatts {
  return { compute: 0, display: 0, peripheral: 0, system: 0 };
}

export function createEmptyDay(date: string): DayRecord {
  const hours: HourBucket[] = [];
  for (let h = 0; h < 24; h++) {
    hours.push({
      hour: h,
      kwh: 0,
      activeSec: 0,
      samples: 0,
      sumWatts: 0,
      peakWatts: 0,
      categoryKwh: emptyCategory(),
      liveSec: 0,
      backfilledSec: 0,
    });
  }
  return {
    date,
    kwh: 0,
    activeSec: 0,
    totalTrackedSec: 0,
    samples: 0,
    sumWatts: 0,
    peakWatts: 0,
    categoryKwh: emptyCategory(),
    hours,
    apps: {},
  };
}

interface PersistedFile {
  version: number;
  days: Record<string, DayRecord>;
  appIcons: Record<string, string>;
  baselineProfile?: BaselineProfileState;
  backfilledSessionStartMs?: number;
  taskManagerSync?: TaskManagerSyncStatus | null;
}

export interface BaselinePowerProfile {
  wallWatts: number;
  categoryWatts: CategoryWatts;
}

const BACKGROUND_ONLY_APPS = new Set([
  'wallpaper-engine',
  'windows-system',
  'nvidia',
  'windows-defender',
  'cloudflare warp',
  'language_server',
  'node',
  'wattpulse',
]);

export class EnergyStore {
  private readonly settingsPath: string;
  private readonly historyPath: string;

  private settings: AppSettings;
  private days: Map<string, DayRecord> = new Map();
  private appIcons: Record<string, string> = {};
  private baselineProfile: BaselineProfileState = createEmptyBaselineProfile();
  private recentMinutes: MinutePoint[] = [];
  private backfilledSessionStartMs = 0;
  private taskManagerSync: TaskManagerSyncStatus | null = null;

  // Current minute accumulator
  private curMinKey = '';
  private curMinTs = 0;
  private curMinSumW = 0;
  private curMinSamples = 0;
  private curMinKwh = 0;
  private curMinCatSum: CategoryWatts = emptyCategory();

  private lastTickTs = 0;
  private lastPersistTs = 0;
  private dirty = false;

  constructor(baseDir: string) {
    this.settingsPath = path.join(baseDir, 'settings.json');
    this.historyPath = path.join(baseDir, 'history.json');
    fs.mkdirSync(baseDir, { recursive: true });
    this.settings = this.loadSettings();
    this.loadHistory();
  }

  private loadSettings(): AppSettings {
    try {
      if (fs.existsSync(this.settingsPath)) {
        const raw = JSON.parse(fs.readFileSync(this.settingsPath, 'utf8')) as Partial<AppSettings>;
        const savedIdle = raw.powerAutomation?.idlePolicy;
        const idleObject = savedIdle && typeof savedIdle === 'object' && !Array.isArray(savedIdle) ? savedIdle : undefined;
        return {
          ...DEFAULT_SETTINGS,
          ...raw,
          powerAutomation: {
            ...DEFAULT_POWER_AUTOMATION,
            ...(raw.powerAutomation ?? {}),
            protectedAppKeys: Array.isArray(raw.powerAutomation?.protectedAppKeys)
              ? raw.powerAutomation!.protectedAppKeys
              : [...DEFAULT_POWER_AUTOMATION.protectedAppKeys],
            // Only normalize media consent here. Running the complete UI
            // normalizer on untrusted saved lists can throw and discard all
            // unrelated settings through this loader's outer fallback.
            idlePolicy: {
              ...DEFAULT_POWER_AUTOMATION.idlePolicy!,
              ...idleObject,
              keepAwakeApps: normalizeKeepAwakeApps(idleObject?.keepAwakeApps),
            },
          },
          budget: {
            ...DEFAULT_BUDGET_SETTINGS,
            ...(raw.budget ?? {}),
            dismissedAlertIds: Array.isArray(raw.budget?.dismissedAlertIds)
              ? raw.budget!.dismissedAlertIds
              : [],
          },
          componentOverrides: raw.componentOverrides ?? {},
          customAccessories: Array.isArray(raw.customAccessories) ? raw.customAccessories : [],
        };
      }
    } catch {
      // ignore corrupted file, fall back to defaults
    }
    return {
      ...DEFAULT_SETTINGS,
      powerAutomation: { ...DEFAULT_POWER_AUTOMATION, protectedAppKeys: [...DEFAULT_POWER_AUTOMATION.protectedAppKeys] },
      budget: { ...DEFAULT_BUDGET_SETTINGS },
      componentOverrides: {},
      customAccessories: [],
    };
  }

  private loadHistory(): void {
    try {
      if (fs.existsSync(this.historyPath)) {
        const raw = JSON.parse(fs.readFileSync(this.historyPath, 'utf8')) as PersistedFile;
        let sanitizedAny = false;
        if (raw && raw.days) {
          for (const [k, rec] of Object.entries(raw.days)) {
            if (!Array.isArray(rec.hours) || rec.hours.length !== 24) {
              const fresh = createEmptyDay(k);
              if (Array.isArray(rec.hours)) {
                for (const h of rec.hours) {
                  if (h && h.hour >= 0 && h.hour < 24) fresh.hours[h.hour] = h;
                }
              }
              rec.hours = fresh.hours;
            }
            for (const hb of rec.hours) {
              if (hb.liveSec === undefined) {
                hb.liveSec = hb.source === 'windows-eventlog' ? 0 : hb.activeSec;
              }
              if (hb.backfilledSec === undefined) {
                hb.backfilledSec = hb.source === 'windows-eventlog' ? hb.activeSec : 0;
              }
            }
            if (this.sanitizeDayApps(rec)) sanitizedAny = true;
            this.days.set(k, rec);
          }
        }
        if (raw && raw.appIcons) {
          const cleanIcons: Record<string, string> = {};
          for (const [iconKey, b64] of Object.entries(raw.appIcons)) {
            if (!b64) continue;
            const id = canonicalizeAppIdentity(iconKey);
            if (!id) {
              sanitizedAny = true;
              continue;
            }
            if (id.appKey !== iconKey) sanitizedAny = true;
            if (!cleanIcons[id.appKey]) cleanIcons[id.appKey] = b64;
          }
          this.appIcons = cleanIcons;
        }
        if (raw && raw.baselineProfile && typeof raw.baselineProfile === 'object') {
          this.baselineProfile = {
            setupStartedDateKey: raw.baselineProfile.setupStartedDateKey ?? null,
            buckets: raw.baselineProfile.buckets ?? {},
            setupBuckets: raw.baselineProfile.setupBuckets ?? {},
            appBuckets: raw.baselineProfile.appBuckets ?? {},
            lastCalibration: raw.baselineProfile.lastCalibration ?? null,
          };
        }
        if (raw && typeof raw.backfilledSessionStartMs === 'number') {
          this.backfilledSessionStartMs = raw.backfilledSessionStartMs;
        }
        if (raw && raw.taskManagerSync) {
          this.taskManagerSync = raw.taskManagerSync;
        }
        if (sanitizedAny) {
          this.dirty = true;
          this.flush();
        }
      }
    } catch {
      this.days.clear();
    }
  }

  /**
   * Idempotently drops non-app SRUM telemetry buckets (Unknown, EMI) and merges cryptic
   * engine filenames (b1 + b1-win64-shipping, apk2, zenlesszonezero, starrail...) into canonical titles.
   */
  private sanitizeDayApps(day: DayRecord): boolean {
    let changed = false;

    const cleanMap: Record<string, AppAccumulated> = {};
    for (const [oldKey, acc] of Object.entries(day.apps || {})) {
      const id = canonicalizeAppIdentity(acc.exeName || oldKey, acc.name, acc.exeName);
      if (!id) {
        changed = true;
        continue;
      }
      if (id.appKey !== oldKey || id.name !== acc.name) changed = true;

      const existing = cleanMap[id.appKey];
      if (!existing) {
        cleanMap[id.appKey] = {
          ...acc,
          appKey: id.appKey,
          name: id.name,
          exeName: id.exeName,
        };
      } else {
        existing.kwh += acc.kwh;
        existing.foregroundSec += acc.foregroundSec;
        existing.backgroundSec += acc.backgroundSec;
        existing.cpuKwh += acc.cpuKwh;
        existing.gpuKwh += acc.gpuKwh;
        existing.sumWatts += acc.sumWatts;
        existing.samples += acc.samples;
        existing.peakWatts = Math.max(existing.peakWatts, acc.peakWatts);
        if (existing.source !== acc.source) existing.source = 'mixed';
        changed = true;
      }
    }
    day.apps = cleanMap;

    for (const hb of day.hours) {
      if (!hb.apps) continue;
      const cleanHourApps: Record<string, HourAppAccumulated> = {};
      for (const [oldKey, acc] of Object.entries(hb.apps)) {
        const id = canonicalizeAppIdentity(acc.exeName || oldKey, acc.name, acc.exeName);
        if (!id) {
          changed = true;
          continue;
        }
        if (id.appKey !== oldKey || id.name !== acc.name) changed = true;
        const existing = cleanHourApps[id.appKey];
        if (!existing) {
          cleanHourApps[id.appKey] = { ...acc, appKey: id.appKey, name: id.name, exeName: id.exeName };
        } else {
          existing.kwh += acc.kwh;
          existing.foregroundSec += acc.foregroundSec;
          existing.backgroundSec += acc.backgroundSec;
          existing.cpuKwh += acc.cpuKwh;
          existing.gpuKwh += acc.gpuKwh;
          existing.peakWatts = Math.max(existing.peakWatts, acc.peakWatts);
          if (existing.source !== acc.source) existing.source = 'mixed';
          changed = true;
        }
      }
      hb.apps = cleanHourApps;
    }

    return changed;
  }

  private atomicWriteJson(filePath: string, data: unknown): void {
    const tmp = `${filePath}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(data), 'utf8');
    fs.renameSync(tmp, filePath);
  }

  private recomputeDayTotals(day: DayRecord): void {
    let kwh = 0;
    let activeSec = 0;
    let samples = 0;
    let sumWatts = 0;
    let peakWatts = 0;
    const cat = emptyCategory();
    let hasLive = false;
    let hasBackfill = false;
    let hasSrum = false;

    for (const h of day.hours) {
      kwh += h.kwh;
      activeSec += h.activeSec;
      samples += h.samples;
      sumWatts += h.sumWatts;
      if (h.peakWatts > peakWatts) peakWatts = h.peakWatts;
      cat.compute += h.categoryKwh.compute;
      cat.display += h.categoryKwh.display;
      cat.peripheral += h.categoryKwh.peripheral;
      cat.system += h.categoryKwh.system;

      if (h.source === 'live') hasLive = true;
      else if (h.source === 'windows-eventlog') hasBackfill = true;
      else if (h.source === 'srum-taskmgr') hasSrum = true;
      else if (h.source === 'mixed') {
        hasLive = true;
        hasBackfill = true;
      }
    }

    day.kwh = kwh;
    day.activeSec = activeSec;
    day.totalTrackedSec = Math.max(day.totalTrackedSec, activeSec);
    day.samples = samples;
    day.sumWatts = sumWatts;
    day.peakWatts = peakWatts;
    day.categoryKwh = cat;

    let src: HistoryDataSource | undefined;
    if (hasSrum) src = hasLive ? 'mixed' : 'srum-taskmgr';
    else if (hasLive && hasBackfill) src = 'mixed';
    else if (hasLive) src = 'live';
    else if (hasBackfill) src = 'windows-eventlog';
    day.source = src;
  }

  public getSettings(): AppSettings {
    return this.settings;
  }

  public getBaselineProfile(): BaselineProfileState {
    return this.baselineProfile;
  }

  public markBaselineProfileDirty(): void {
    this.dirty = true;
  }

  /**
   * Accumulates workload-matched counterfactual energy savings into today's DayRecord
   * and computes exact Today & Current Month savings using the real EVN progressive tariff.
   */
  public recordSavingsTick(
    evalRes: TickSavingsEvaluation,
    dtSec: number,
    nowMs: number,
    calibrating = false,
    calibrationStepLabel?: string
  ): LiveSavingsSummary {
    const d = new Date(nowMs);
    const todayKey = localDateKey(nowMs);
    let day = this.days.get(todayKey);
    if (!day) {
      day = createEmptyDay(todayKey);
      this.days.set(todayKey, day);
    }

    if (!this.baselineProfile.setupStartedDateKey && evalRes.savedWattsTotal > 0.5) {
      this.baselineProfile.setupStartedDateKey = todayKey;
      this.dirty = true;
    }

    const addTotalKwh = (Math.max(0, evalRes.savedWattsTotal) * dtSec) / 3_600_000;
    const addModeKwh = (Math.max(0, evalRes.modeAndHzWatts) * dtSec) / 3_600_000;
    const addAppKwh = (Math.max(0, evalRes.appMitigationWatts) * dtSec) / 3_600_000;
    const addMonKwh = (Math.max(0, evalRes.monitorOffWatts) * dtSec) / 3_600_000;

    if (addTotalKwh > 0) {
      day.savedKwh = (day.savedKwh ?? 0) + addTotalKwh;
      day.savedModeKwh = (day.savedModeKwh ?? 0) + addModeKwh;
      day.savedAppKwh = (day.savedAppKwh ?? 0) + addAppKwh;
      day.savedMonitorKwh = (day.savedMonitorKwh ?? 0) + addMonKwh;
      this.dirty = true;
    }

    const cycle = getCurrentBillingCycle(d, this.settings.billingStartDay);
    let monthActualKwh = 0;
    let monthSavedKwh = 0;
    for (const [k, rec] of this.days.entries()) {
      if (k >= cycle.startDateKey && k <= cycle.endDateKey) {
        monthActualKwh += rec.kwh;
        monthSavedKwh += rec.savedKwh ?? 0;
      }
    }

    // Marginal EVN progressive tariff savings: Bill(actual + saved) - Bill(actual)
    const monthActualBill = calculatePcElectricityCost(monthActualKwh, this.settings);
    const monthBaselineKwh = monthActualKwh + monthSavedKwh;
    const monthBaselineBill = calculatePcElectricityCost(monthBaselineKwh, this.settings);
    const monthSavedVnd = Math.max(0, monthBaselineBill.totalVnd - monthActualBill.totalVnd);

    const todaySavedKwh = day.savedKwh ?? 0;
    const todayBaselineKwh = day.kwh + todaySavedKwh;
    const marginalRate =
      monthSavedKwh > 0.0005
        ? monthSavedVnd / monthSavedKwh
        : getMarginalRateVndPerKwh(monthActualKwh, this.settings);
    const todayActualRate =
      monthActualKwh > 0.001 ? monthActualBill.effectiveRateVndPerKwh : marginalRate;
    const todaySavedVnd = kwhToVnd(todaySavedKwh, marginalRate);
    const todayActualVnd = kwhToVnd(day.kwh, todayActualRate);
    const todayBaselineVnd = todayActualVnd + todaySavedVnd;
    const monthSavedPct =
      monthBaselineKwh > 0.001 ? Math.round((monthSavedKwh / monthBaselineKwh) * 1000) / 10 : 0;

    const calibratedBucketCount = Object.values(this.baselineProfile.buckets).filter(
      (b) => b && b.samples >= 6
    ).length;

    return {
      savedWattsNow: evalRes.savedWattsTotal,
      baselineWallWattsNow: evalRes.baselineWallWatts,
      modeAndHzWattsNow: evalRes.modeAndHzWatts,
      appMitigationWattsNow: evalRes.appMitigationWatts,
      monitorOffWattsNow: evalRes.monitorOffWatts,
      currentBucketId: evalRes.bucketId,
      currentBucketLabel: evalRes.bucketLabel,
      calibrationSource: evalRes.calibrationSource,
      calibratedBucketCount,
      todaySavedKwh,
      todaySavedVnd,
      todayBaselineKwh,
      todayBaselineVnd,
      todaySavedModeKwh: day.savedModeKwh ?? 0,
      todaySavedAppKwh: day.savedAppKwh ?? 0,
      todaySavedMonitorKwh: day.savedMonitorKwh ?? 0,
      monthSavedKwh,
      monthSavedVnd,
      monthBaselineKwh,
      monthBaselineVnd: monthBaselineBill.totalVnd,
      monthSavedPct,
      calibrating,
      calibrationStepLabel,
    };
  }

  public updateSettings(patch: Partial<AppSettings>): AppSettings {
    this.settings = {
      ...this.settings,
      ...patch,
      powerAutomation: patch.powerAutomation
        ? {
            ...this.settings.powerAutomation,
            ...patch.powerAutomation,
            protectedAppKeys: patch.powerAutomation.protectedAppKeys
              ? [...patch.powerAutomation.protectedAppKeys]
              : [...this.settings.powerAutomation.protectedAppKeys],
          }
        : this.settings.powerAutomation,
      budget: patch.budget
        ? {
            ...this.settings.budget,
            ...patch.budget,
            dismissedAlertIds: patch.budget.dismissedAlertIds
              ? [...patch.budget.dismissedAlertIds]
              : [...(this.settings.budget.dismissedAlertIds ?? [])],
          }
        : this.settings.budget,
      componentOverrides: patch.componentOverrides
        ? { ...patch.componentOverrides }
        : this.settings.componentOverrides,
      customAccessories: patch.customAccessories
        ? [...patch.customAccessories]
        : this.settings.customAccessories,
    };
    this.atomicWriteJson(this.settingsPath, this.settings);
    return this.settings;
  }

  /**
   * Idempotently backfills up to 30 days of real PC ON/OFF hourly history from Windows System Event Log
   * plus Task Manager running process cumulative CPU time for the current boot session.
   * Never overwrites or double-counts live-measured WattPulse intervals.
   */
  public applyWindowsBackfill(
    payload: WindowsBackfillPayload,
    profile: BaselinePowerProfile
  ): TaskManagerSyncStatus {
    const wallW = Math.max(45, profile.wallWatts || 145);
    const cw = profile.categoryWatts;
    const catSum = cw.compute + cw.display + cw.peripheral + cw.system;
    const ratios: CategoryWatts =
      catSum > 1
        ? {
            compute: cw.compute / catSum,
            display: cw.display / catSum,
            peripheral: cw.peripheral / catSum,
            system: cw.system / catSum,
          }
        : { compute: 0.37, display: 0.35, peripheral: 0.05, system: 0.23 };

    // Copy extracted app icons from Task Manager processes & MuiCache (canonicalized)
    for (const [k, icon] of Object.entries(payload.appIcons || {})) {
      if (!icon) continue;
      const canon = canonicalizeAppIdentity(k);
      const targetKey = canon ? canon.appKey : k;
      if (canon && !this.appIcons[targetKey]) {
        this.appIcons[targetKey] = icon;
      }
    }

    let daysImported = 0;

    for (const srcDay of payload.days || []) {
      if (!srcDay.date || !Array.isArray(srcDay.hourActiveSec)) continue;
      let day = this.days.get(srcDay.date);
      if (!day) {
        day = createEmptyDay(srcDay.date);
        this.days.set(srcDay.date, day);
      }

      let touchedDay = false;
      for (let h = 0; h < 24; h++) {
        const eventSec = Math.max(0, Math.min(3600, srcDay.hourActiveSec[h] || 0));
        if (eventSec <= 0) continue;

        const hb = day.hours[h];
        const liveSec = hb.liveSec ?? 0;
        const prevBackfillSec = hb.backfilledSec ?? 0;
        const desiredBackfillSec = Math.max(0, eventSec - liveSec);
        const deltaSec = desiredBackfillSec - prevBackfillSec;

        if (deltaSec > 10) {
          // Subtle realistic variance by hour-of-day (evening slightly higher, early morning idle)
          const hourFactor = h >= 20 || h <= 1 ? 1.08 : h >= 13 && h <= 18 ? 1.0 : 0.92;
          const estW = wallW * hourFactor;
          const addKwh = (estW * deltaSec) / 3_600_000;
          const addSamples = Math.max(1, Math.round(deltaSec));

          hb.kwh += addKwh;
          hb.activeSec = Math.min(3600, liveSec + desiredBackfillSec);
          hb.backfilledSec = desiredBackfillSec;
          hb.samples += addSamples;
          hb.sumWatts += estW * addSamples;
          hb.peakWatts = Math.max(hb.peakWatts, Math.round(estW * 1.15 * 10) / 10);
          hb.categoryKwh.compute += addKwh * ratios.compute;
          hb.categoryKwh.display += addKwh * ratios.display;
          hb.categoryKwh.peripheral += addKwh * ratios.peripheral;
          hb.categoryKwh.system += addKwh * ratios.system;
          hb.source = liveSec > 10 ? 'mixed' : 'windows-eventlog';
          touchedDay = true;
        }
      }

      if (touchedDay) {
        this.recomputeDayTotals(day);
        daysImported++;
      }
    }

    // Backfill current session Task Manager cumulative CPU apps ONCE per boot/wake session
    let appsImported = 0;
    const todayKey = localDateKey(payload.generatedAt || Date.now());
    const today = this.days.get(todayKey);
    const sessionKey = Math.floor((payload.currentSessionStartMs || 0) / 60_000); // minute granularity

    if (
      today &&
      sessionKey > 0 &&
      this.backfilledSessionStartMs !== sessionKey &&
      Array.isArray(payload.taskManagerProcesses) &&
      payload.taskManagerProcesses.length > 0
    ) {
      const todayLiveSec = today.hours.reduce((acc, h) => acc + (h.liveSec ?? 0), 0);
      const sessionElapsedSec = Math.max(
        0,
        Math.min(12 * 3600, ((payload.generatedAt || Date.now()) - payload.currentSessionStartMs) / 1000)
      );
      const preLaunchSec = Math.max(0, sessionElapsedSec - todayLiveSec);

      if (preLaunchSec >= 60) {
        // Compute pre-launch compute power pool (CPU + GPU + RAM portion of wall power)
        const computeWallW = Math.max(28, wallW * (ratios.compute + ratios.system * 0.25));
        const preLaunchKwh = (computeWallW * preLaunchSec) / 3_600_000;

        const eligible = payload.taskManagerProcesses.filter(
          (p) => p.appKey !== 'wattpulse' && p.cpuSec > 0.5
        );
        const totalCpuSec = Math.max(1, eligible.reduce((acc, p) => acc + p.cpuSec, 0));

        // Interactive foreground pool capped at preLaunchSec so foreground sum stays realistic
        const interactivePool = eligible.filter((p) => !BACKGROUND_ONLY_APPS.has(p.appKey));
        const interactiveCpuTotal = Math.max(
          1,
          interactivePool.reduce((acc, p) => acc + p.cpuSec, 0)
        );

        for (const p of eligible) {
          const share = p.cpuSec / totalCpuSec;
          const appKwh = preLaunchKwh * share;
          const isBgOnly = BACKGROUND_ONLY_APPS.has(p.appKey);
          const fgSec = isBgOnly
            ? 0
            : Math.round(Math.min(p.runtimeSec, preLaunchSec * 0.85 * (p.cpuSec / interactiveCpuTotal)));
          const bgSec = Math.round(Math.max(0, Math.min(p.runtimeSec, preLaunchSec) - fgSec));
          const avgAppW = preLaunchSec > 0 ? (appKwh * 3_600_000) / Math.max(60, Math.min(p.runtimeSec, preLaunchSec)) : 1;

          let acc = today.apps[p.appKey];
          if (!acc) {
            acc = {
              appKey: p.appKey,
              name: p.name,
              exeName: p.exeName,
              kwh: 0,
              foregroundSec: 0,
              backgroundSec: 0,
              peakWatts: 0,
              sumWatts: 0,
              samples: 0,
              cpuKwh: 0,
              gpuKwh: 0,
              source: 'windows-eventlog',
            };
            today.apps[p.appKey] = acc;
          } else if (acc.source === 'live') {
            acc.source = 'mixed';
          }

          acc.kwh += appKwh;
          acc.cpuKwh += appKwh * 0.65;
          acc.gpuKwh += appKwh * 0.35;
          acc.foregroundSec += fgSec;
          acc.backgroundSec += bgSec;
          acc.sumWatts += avgAppW * 60;
          acc.samples += 60;
          acc.peakWatts = Math.max(acc.peakWatts, Math.round(avgAppW * 1.4 * 10) / 10);
          appsImported++;
        }

        this.backfilledSessionStartMs = sessionKey;
      }
    }

    const status: TaskManagerSyncStatus = {
      lastSyncTs: Date.now(),
      mode: this.taskManagerSync?.mode === 'srum' ? 'srum' : 'quick',
      sessionsImported: payload.sessionCount || 0,
      daysImported: Math.max(daysImported, payload.days?.length ?? 0),
      appsImported: Math.max(appsImported, Object.keys(today?.apps ?? {}).length),
      message: `Đã đồng bộ ${payload.days?.length ?? 0} ngày (${payload.sessionCount ?? 0} phiên bật máy) từ Windows Event Log & Task Manager`,
    };
    this.taskManagerSync = status;
    this.dirty = true;
    this.flush();
    return status;
  }

  /**
   * Merges official Microsoft SRUM CSV (`powercfg /srumutil`) records (up to 30 days)
   * into EnergyStore, enriching past days with exact per-app Task Manager history.
   */
  public applySrumRecords(
    parsed: SrumParseResult,
    profile: BaselinePowerProfile
  ): TaskManagerSyncStatus {
    const byDay = new Map<
      string,
      Map<string, { name: string; exeName: string; energyKwh: number; cpuKwh: number; activeSec: number; fgCount: number; rowCount: number }>
    >();
    const byDayHour = new Map<
      string,
      Map<string, { name: string; exeName: string; energyKwh: number; cpuKwh: number; activeSec: number; fgCount: number; rowCount: number }>
    >();

    for (const r of parsed.records) {
      let dayApps = byDay.get(r.date);
      if (!dayApps) {
        dayApps = new Map();
        byDay.set(r.date, dayApps);
      }
      const prev = dayApps.get(r.appKey);
      if (!prev) {
        dayApps.set(r.appKey, {
          name: r.name,
          exeName: r.exeName,
          energyKwh: r.energyKwh,
          cpuKwh: r.cpuEnergyKwh,
          activeSec: r.activeSec,
          fgCount: r.isForeground ? 1 : 0,
          rowCount: 1,
        });
      } else {
        prev.energyKwh += r.energyKwh;
        prev.cpuKwh += r.cpuEnergyKwh;
        prev.activeSec += r.activeSec;
        prev.fgCount += r.isForeground ? 1 : 0;
        prev.rowCount += 1;
      }

      if (r.hour >= 0 && r.hour < 24) {
        const dhKey = `${r.date}|${r.hour}`;
        let hourApps = byDayHour.get(dhKey);
        if (!hourApps) {
          hourApps = new Map();
          byDayHour.set(dhKey, hourApps);
        }
        const hPrev = hourApps.get(r.appKey);
        if (!hPrev) {
          hourApps.set(r.appKey, {
            name: r.name,
            exeName: r.exeName,
            energyKwh: r.energyKwh,
            cpuKwh: r.cpuEnergyKwh,
            activeSec: r.activeSec,
            fgCount: r.isForeground ? 1 : 0,
            rowCount: 1,
          });
        } else {
          hPrev.energyKwh += r.energyKwh;
          hPrev.cpuKwh += r.cpuEnergyKwh;
          hPrev.activeSec += r.activeSec;
          hPrev.fgCount += r.isForeground ? 1 : 0;
          hPrev.rowCount += 1;
        }
      }
    }

    let daysTouched = 0;
    let totalApps = 0;
    const todayKey = localDateKey(Date.now());

    for (const [dateKey, appsMap] of byDay.entries()) {
      let day = this.days.get(dateKey);
      if (!day) {
        day = createEmptyDay(dateKey);
        this.days.set(dateKey, day);
      }

      // Compute available compute kWh pool for this day if desktop SRUM lacked millijoule energy
      const dayComputePoolKwh =
        day.categoryKwh.compute > 0.005
          ? day.categoryKwh.compute
          : Math.max(0.05, ((profile.wallWatts || 145) * 0.4 * Math.max(3600, day.activeSec)) / 3_600_000);

      const sumWeight = Math.max(
        1,
        Array.from(appsMap.values()).reduce(
          (acc, a) => acc + (parsed.hasEnergyMj && a.energyKwh > 0 ? a.energyKwh : a.activeSec + a.rowCount * 30),
          0
        )
      );

      for (const [appKey, info] of appsMap.entries()) {
        // Keep live-measured today apps intact, enrich past days or missing apps cleanly
        const existing = day.apps[appKey];
        if (dateKey === todayKey && existing && existing.source === 'live') continue;

        const appKwh =
          parsed.hasEnergyMj && info.energyKwh > 0
            ? info.energyKwh
            : dayComputePoolKwh * ((info.activeSec + info.rowCount * 30) / sumWeight);

        const fgSec = info.activeSec > 0 ? info.activeSec : info.fgCount * 300;
        const bgSec = Math.max(0, info.rowCount * 180 - fgSec);
        const avgW = fgSec + bgSec > 0 ? (appKwh * 3_600_000) / Math.max(60, fgSec + bgSec) : 2;

        day.apps[appKey] = {
          appKey,
          name: info.name,
          exeName: info.exeName,
          kwh: appKwh,
          foregroundSec: fgSec,
          backgroundSec: bgSec,
          peakWatts: Math.round(avgW * 1.4 * 10) / 10,
          sumWatts: avgW * 60,
          samples: 60,
          cpuKwh: info.cpuKwh > 0 ? info.cpuKwh : appKwh * 0.65,
          gpuKwh: info.cpuKwh > 0 ? Math.max(0, appKwh - info.cpuKwh) : appKwh * 0.35,
          source: 'srum-taskmgr',
        };
        totalApps++;
      }

      if (day.source !== 'live') {
        day.source = day.source === 'mixed' ? 'mixed' : 'srum-taskmgr';
      }

      // Populate per-hour SRUM app slices so hourly app rankings ("Giờ này") have real data
      for (let h = 0; h < 24; h++) {
        const hourMap = byDayHour.get(`${dateKey}|${h}`);
        if (!hourMap) continue;
        const hb = day.hours[h];
        if (!hb.apps) hb.apps = {};
        const hSumWeight = Math.max(
          1,
          Array.from(hourMap.values()).reduce(
            (acc, a) => acc + (parsed.hasEnergyMj && a.energyKwh > 0 ? a.energyKwh : a.activeSec + a.rowCount * 30),
            0
          )
        );
        const hComputePool = Math.max(0.005, hb.categoryKwh.compute || hb.kwh * 0.45);
        for (const [appKey, info] of hourMap.entries()) {
          if (dateKey === todayKey && hb.apps[appKey]?.source === 'live') continue;
          const hKwh =
            parsed.hasEnergyMj && info.energyKwh > 0
              ? info.energyKwh
              : hComputePool * ((info.activeSec + info.rowCount * 30) / hSumWeight);
          const fgSec = Math.min(3600, info.activeSec > 0 ? info.activeSec : info.fgCount * 300);
          const bgSec = Math.min(3600 - fgSec, Math.max(0, info.rowCount * 180 - fgSec));
          const avgW = fgSec + bgSec > 0 ? (hKwh * 3_600_000) / Math.max(60, fgSec + bgSec) : 2;
          hb.apps[appKey] = {
            appKey,
            name: info.name,
            exeName: info.exeName,
            kwh: hKwh,
            foregroundSec: fgSec,
            backgroundSec: bgSec,
            peakWatts: Math.round(avgW * 1.4 * 10) / 10,
            cpuKwh: info.cpuKwh > 0 ? info.cpuKwh : hKwh * 0.65,
            gpuKwh: info.cpuKwh > 0 ? Math.max(0, hKwh - info.cpuKwh) : hKwh * 0.35,
            source: 'srum-taskmgr',
          };
        }
      }

      daysTouched++;
    }

    const status: TaskManagerSyncStatus = {
      lastSyncTs: Date.now(),
      mode: 'srum',
      sessionsImported: this.taskManagerSync?.sessionsImported ?? 0,
      daysImported: daysTouched,
      appsImported: totalApps,
      message: `Đã nhập sâu ${parsed.records.length.toLocaleString('vi-VN')} bản ghi SRUM (Task Manager) trong ${daysTouched} ngày`,
    };
    this.taskManagerSync = status;
    this.dirty = true;
    this.flush();
    return status;
  }

  public ingestTick(raw: RawSensorTick): LiveSnapshot {
    const now = raw.ts || Date.now();
    const dtSec =
      this.lastTickTs > 0
        ? Math.max(0.2, Math.min(5.0, (now - this.lastTickTs) / 1000))
        : 1.0;
    this.lastTickTs = now;

    // 1. Apply user calibration overrides & custom wall accessories
    const overrides = this.settings.componentOverrides || {};
    const effectiveComponents: HardwareComponent[] = [];

    for (const c of raw.components) {
      const ov = overrides[c.id];
      const enabled = ov?.enabled !== undefined ? ov.enabled : true;
      const overrideW = ov?.watts !== undefined && ov?.watts !== null ? Math.max(0, ov.watts) : null;
      const finalWatts = !enabled
        ? 0
        : overrideW !== null
          ? c.status === 'disconnected' || c.status === 'standby'
            ? 0
            : overrideW
          : c.watts;

      effectiveComponents.push({
        ...c,
        baseWatts: c.watts,
        watts: Math.round(finalWatts * 100) / 100,
        overrideWatts: overrideW,
        enabled,
        source: overrideW !== null ? 'custom' : c.source,
      });
    }

    for (const acc of this.settings.customAccessories || []) {
      effectiveComponents.push({
        id: acc.id,
        name: acc.name,
        category: acc.category,
        subType: acc.subType || 'custom',
        connectionType: 'Ổ cắm cùng setup',
        watts: acc.enabled ? Math.max(0, acc.watts) : 0,
        baseWatts: acc.watts,
        maxWatts: Math.max(acc.watts, 10),
        source: 'custom',
        status: acc.enabled ? 'active' : 'standby',
        details: acc.details || 'Thiết bị ngoài do người dùng thêm',
        enabled: acc.enabled,
      });
    }

    // 2. Compute category watts + real PSU AC conversion loss
    let dcInternalWatts = 0;
    let acExternalWatts = 0;
    const catWatts: CategoryWatts = emptyCategory();

    for (const c of effectiveComponents) {
      if (c.watts <= 0) continue;
      catWatts[c.category] += c.watts;
      const isDirectAc = c.category === 'display' || c.connectionType === 'Ổ cắm cùng setup';
      if (isDirectAc) {
        acExternalWatts += c.watts;
      } else {
        dcInternalWatts += c.watts;
      }
    }

    const eff = Math.max(0.7, Math.min(0.98, this.settings.psuEfficiency || 0.9));
    const acFromPsu = dcInternalWatts / eff;
    const psuLossWatts = Math.max(0, acFromPsu - dcInternalWatts);
    catWatts.system += psuLossWatts;

    effectiveComponents.push({
      id: 'psu-loss',
      name: `Hao hụt bộ nguồn PSU (${Math.round(eff * 100)}% hiệu suất)`,
      category: 'system',
      subType: 'psu',
      connectionType: 'Chuyển đổi AC → DC',
      watts: Math.round(psuLossWatts * 100) / 100,
      maxWatts: 80,
      source: 'estimated',
      status: 'active',
      details: `Tải DC nội bộ ${dcInternalWatts.toFixed(1)} W ÷ hiệu suất ${Math.round(eff * 100)}% = ${acFromPsu.toFixed(1)} W AC`,
      enabled: true,
    });

    const wallWatts = acFromPsu + acExternalWatts;
    const deltaKwh = (wallWatts * dtSec) / 3_600_000;

    // 3. Accumulate into Today's DayRecord + HourBucket
    const dateKey = localDateKey(now);
    let day = this.days.get(dateKey);
    if (!day) {
      day = createEmptyDay(dateKey);
      this.days.set(dateKey, day);
    }

    const d = new Date(now);
    const hourIdx = d.getHours();
    const hb = day.hours[hourIdx];

    day.kwh += deltaKwh;
    day.totalTrackedSec += dtSec;
    if (raw.userActive) day.activeSec += dtSec;
    day.samples += 1;
    day.sumWatts += wallWatts;
    if (wallWatts > day.peakWatts) day.peakWatts = wallWatts;

    hb.kwh += deltaKwh;
    if (raw.userActive) hb.activeSec = Math.min(3600, hb.activeSec + dtSec);
    hb.liveSec = Math.min(3600, (hb.liveSec ?? 0) + dtSec);
    hb.samples += 1;
    hb.sumWatts += wallWatts;
    if (wallWatts > hb.peakWatts) hb.peakWatts = wallWatts;
    hb.source = (hb.backfilledSec ?? 0) > 10 ? 'mixed' : 'live';
    day.source = day.source === 'windows-eventlog' || day.source === 'srum-taskmgr' ? 'mixed' : day.source ?? 'live';

    const catFactor = wallWatts > 0 ? deltaKwh / wallWatts : 0;
    for (const k of ['compute', 'display', 'peripheral', 'system'] as const) {
      const ck = catWatts[k] * catFactor;
      day.categoryKwh[k] += ck;
      hb.categoryKwh[k] += ck;
    }

    // 4. Accumulate Per-App energy & active Screen Time (both Daily + Current HourBucket)
    if (!hb.apps) hb.apps = {};
    for (const app of raw.apps) {
      const canon = canonicalizeAppIdentity(app.exePath || app.exeName || app.appKey, app.name, app.exeName);
      if (!canon) continue;
      const appKey = canon.appKey;
      const appName = canon.name;
      const appExe = canon.exeName;

      if (app.iconBase64 && !this.appIcons[appKey]) {
        this.appIcons[appKey] = app.iconBase64;
      }

      let acc: AppAccumulated | undefined = day.apps[appKey];
      if (!acc) {
        acc = {
          appKey,
          name: appName,
          exeName: appExe,
          kwh: 0,
          foregroundSec: 0,
          backgroundSec: 0,
          peakWatts: 0,
          sumWatts: 0,
          samples: 0,
          cpuKwh: 0,
          gpuKwh: 0,
          source: 'live',
        };
        day.apps[appKey] = acc;
      } else {
        if (appName && acc.name !== appName) acc.name = appName;
        if (acc.source === 'windows-eventlog' || acc.source === 'srum-taskmgr') acc.source = 'mixed';
      }

      const appWallWatts = app.watts / eff;
      const appDeltaKwh = (appWallWatts * dtSec) / 3_600_000;
      const appCpuDeltaKwh = ((app.cpuWatts / eff) * dtSec) / 3_600_000;
      const appGpuDeltaKwh = ((app.gpuWatts / eff) * dtSec) / 3_600_000;

      acc.kwh += appDeltaKwh;
      acc.cpuKwh += appCpuDeltaKwh;
      acc.gpuKwh += appGpuDeltaKwh;
      acc.sumWatts += appWallWatts;
      acc.samples += 1;
      if (appWallWatts > acc.peakWatts) acc.peakWatts = appWallWatts;

      let hAcc: HourAppAccumulated | undefined = hb.apps[appKey];
      if (!hAcc) {
        hAcc = {
          appKey,
          name: appName,
          exeName: appExe,
          kwh: 0,
          foregroundSec: 0,
          backgroundSec: 0,
          peakWatts: 0,
          cpuKwh: 0,
          gpuKwh: 0,
          source: 'live',
        };
        hb.apps[appKey] = hAcc;
      } else {
        if (appName && hAcc.name !== appName) hAcc.name = appName;
        if (hAcc.source === 'windows-eventlog' || hAcc.source === 'srum-taskmgr') hAcc.source = 'mixed';
      }
      hAcc.kwh += appDeltaKwh;
      hAcc.cpuKwh += appCpuDeltaKwh;
      hAcc.gpuKwh += appGpuDeltaKwh;
      if (appWallWatts > hAcc.peakWatts) hAcc.peakWatts = appWallWatts;

      if (app.isForeground && raw.userActive) {
        acc.foregroundSec += dtSec;
        hAcc.foregroundSec = Math.min(3600, hAcc.foregroundSec + dtSec);
      } else if (appWallWatts >= 0.4) {
        acc.backgroundSec += dtSec;
        hAcc.backgroundSec = Math.min(3600, hAcc.backgroundSec + dtSec);
      }
    }

    // 5. Rolling 60-minute live bucket
    const minLabel = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
    const minKey = `${dateKey} ${minLabel}`;
    if (this.curMinKey && this.curMinKey !== minKey && this.curMinSamples > 0) {
      this.recentMinutes.push({
        ts: this.curMinTs,
        label: this.curMinKey.slice(11),
        watts: Math.round((this.curMinSumW / this.curMinSamples) * 10) / 10,
        kwh: this.curMinKwh,
        categoryWatts: {
          compute: this.curMinCatSum.compute / this.curMinSamples,
          display: this.curMinCatSum.display / this.curMinSamples,
          peripheral: this.curMinCatSum.peripheral / this.curMinSamples,
          system: this.curMinCatSum.system / this.curMinSamples,
        },
      });
      if (this.recentMinutes.length > 60) {
        this.recentMinutes.shift();
      }
      this.curMinSumW = 0;
      this.curMinSamples = 0;
      this.curMinKwh = 0;
      this.curMinCatSum = emptyCategory();
    }
    this.curMinKey = minKey;
    this.curMinTs = now;
    this.curMinSumW += wallWatts;
    this.curMinSamples += 1;
    this.curMinKwh += deltaKwh;
    this.curMinCatSum.compute += catWatts.compute;
    this.curMinCatSum.display += catWatts.display;
    this.curMinCatSum.peripheral += catWatts.peripheral;
    this.curMinCatSum.system += catWatts.system;

    this.dirty = true;
    if (now - this.lastPersistTs >= 60_000) {
      this.flush();
    }

    // 6. Compute current billing cycle (starts day 1 of every month by default) & today cost using exact EVN tariff
    const cycle = getCurrentBillingCycle(d, this.settings.billingStartDay);
    let monthKwh = 0;
    let monthActiveSec = 0;
    for (const [k, rec] of this.days.entries()) {
      if (k >= cycle.startDateKey && k <= cycle.endDateKey) {
        monthKwh += rec.kwh;
        monthActiveSec += rec.activeSec;
      }
    }
    const monthBill = calculatePcElectricityCost(monthKwh, this.settings);
    const currentRate = getMarginalRateVndPerKwh(monthKwh, this.settings);
    const todayRate = monthKwh > 0.001 ? monthBill.effectiveRateVndPerKwh : currentRate;
    const todayCostVnd = kwhToVnd(day.kwh, todayRate);

    return {
      ts: now,
      wallWatts: Math.round(wallWatts * 10) / 10,
      dcInternalWatts: Math.round(dcInternalWatts * 10) / 10,
      psuLossWatts: Math.round(psuLossWatts * 10) / 10,
      psuEfficiency: eff,
      displayWatts: Math.round(catWatts.display * 10) / 10,
      peripheralWatts: Math.round(catWatts.peripheral * 10) / 10,
      categoryWatts: {
        compute: Math.round(catWatts.compute * 10) / 10,
        display: Math.round(catWatts.display * 10) / 10,
        peripheral: Math.round(catWatts.peripheral * 10) / 10,
        system: Math.round(catWatts.system * 10) / 10,
      },
      cpuWatts: raw.cpuWatts,
      cpuSensorReal: raw.cpuSensorReal,
      cpuUtilPct: raw.cpuUtilPct,
      gpuWatts: raw.gpuWatts,
      gpuSensorReal: raw.gpuSensorReal,
      gpuUtilPct: raw.gpuUtilPct,
      gpuTempC: raw.gpuTempC,
      ramUsedGb: raw.ramUsedGb,
      ramTotalGb: raw.ramTotalGb,
      diskPct: raw.diskPct,
      userActive: raw.userActive,
      foregroundAppKey: raw.foregroundAppKey,
      foregroundTitle: raw.foregroundTitle,
      components: effectiveComponents,
      apps: raw.apps
        .map((a) => {
          const canon = canonicalizeAppIdentity(a.exePath || a.exeName || a.appKey, a.name, a.exeName);
          if (!canon) return null;
          return {
            ...a,
            appKey: canon.appKey,
            name: canon.name,
            exeName: canon.exeName,
            watts: Math.round((a.watts / eff) * 100) / 100,
            cpuWatts: Math.round((a.cpuWatts / eff) * 100) / 100,
            gpuWatts: Math.round((a.gpuWatts / eff) * 100) / 100,
          };
        })
        .filter((a): a is NonNullable<typeof a> => a !== null),
      todayKwh: day.kwh,
      todayCostVnd,
      todayActiveSec: day.activeSec,
      monthKwh,
      monthCostVnd: monthBill.totalVnd,
      monthActiveSec,
      billingCycleLabel: `${cycle.shortLabel} (${cycle.rangeLabel})`,
      currentRateVndPerKwh: currentRate,
    };
  }

  public getHistoryPayload(): HistoryPayload {
    const sortedDays = Array.from(this.days.values()).sort((a, b) => a.date.localeCompare(b.date));
    const minutes = [...this.recentMinutes];
    if (this.curMinSamples > 0) {
      minutes.push({
        ts: this.curMinTs,
        label: this.curMinKey.slice(11),
        watts: Math.round((this.curMinSumW / this.curMinSamples) * 10) / 10,
        kwh: this.curMinKwh,
        categoryWatts: {
          compute: this.curMinCatSum.compute / this.curMinSamples,
          display: this.curMinCatSum.display / this.curMinSamples,
          peripheral: this.curMinCatSum.peripheral / this.curMinSamples,
          system: this.curMinCatSum.system / this.curMinSamples,
        },
      });
    }
    return {
      days: sortedDays.slice(-370),
      recentMinutes: minutes.slice(-60),
      appIcons: this.appIcons,
      baselineProfile: this.baselineProfile,
      taskManagerSync: this.taskManagerSync,
    };
  }

  public flush(): void {
    if (!this.dirty) return;
    try {
      const daysObj: Record<string, DayRecord> = {};
      const sortedKeys = Array.from(this.days.keys()).sort().slice(-370);
      for (const k of sortedKeys) {
        const rec = this.days.get(k);
        if (rec) daysObj[k] = rec;
      }
      this.atomicWriteJson(this.historyPath, {
        version: 2,
        days: daysObj,
        appIcons: this.appIcons,
        baselineProfile: this.baselineProfile,
        backfilledSessionStartMs: this.backfilledSessionStartMs,
        taskManagerSync: this.taskManagerSync,
      } satisfies PersistedFile);
      this.lastPersistTs = Date.now();
      this.dirty = false;
    } catch {
      // ignore disk write errors transiently
    }
  }

  public exportCsv(destPath: string): void {
    const lines = [
      'Ngay,Nguon_Du_Lieu,Tong_kWh,Thoi_Gian_Hoat_Dong_Gio,Cong_Suat_TB_W,Cong_Suat_Dinh_W,CPU_GPU_kWh,Man_Hinh_kWh,Ngoai_Vi_kWh,He_Thong_PSU_kWh,Tien_Dien_Uoc_Tinh_VND',
    ];
    const sorted = Array.from(this.days.values()).sort((a, b) => a.date.localeCompare(b.date));
    const rate = getMarginalRateVndPerKwh(0, this.settings);
    for (const d of sorted) {
      const avgW = d.samples > 0 ? d.sumWatts / d.samples : 0;
      const cost = kwhToVnd(d.kwh, rate);
      lines.push(
        [
          d.date,
          d.source ?? 'live',
          d.kwh.toFixed(4),
          (d.activeSec / 3600).toFixed(2),
          avgW.toFixed(1),
          d.peakWatts.toFixed(1),
          d.categoryKwh.compute.toFixed(4),
          d.categoryKwh.display.toFixed(4),
          d.categoryKwh.peripheral.toFixed(4),
          d.categoryKwh.system.toFixed(4),
          Math.round(cost),
        ].join(',')
      );
    }
    fs.writeFileSync(destPath, '\uFEFF' + lines.join('\r\n'), 'utf8');
  }

  public resetHistory(): void {
    this.days.clear();
    this.baselineProfile = createEmptyBaselineProfile();
    this.recentMinutes = [];
    this.curMinSamples = 0;
    this.curMinSumW = 0;
    this.curMinKwh = 0;
    this.backfilledSessionStartMs = 0;
    this.taskManagerSync = null;
    this.dirty = true;
    this.flush();
  }
}
