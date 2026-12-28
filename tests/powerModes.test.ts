import { describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS, calculatePcElectricityCost } from '../src/lib/tariff';
import {
  DEFAULT_BUDGET_SETTINGS,
  DEFAULT_POWER_AUTOMATION,
  POWER_MODES,
  computeBudgetProgress,
  computePsuEfficiencyAtLoad,
  isAppProtected,
  resolveModeTargetHz,
  resolveTodayBudgetCardState,
  solveMonthlyKwhForVndBudget,
} from '../src/lib/powerModes';
import { PowerAutomationEngine } from '../electron/automationEngine';
import type { LiveSnapshot, RawSensorTick } from '../src/types/telemetry';

describe('Power Modes, Adaptive Daily Caps & Monthly Goal Engine', () => {
  it('defines 4 distinct escalating power modes from Freedom to Ultra Eco', () => {
    expect(POWER_MODES.map((m) => m.id)).toEqual(['freedom', 'balanced', 'eco', 'ultra']);
    expect(POWER_MODES[0].windowsPlan).toBe('high');
    expect(POWER_MODES[1].windowsPlan).toBe('balanced');
    expect(POWER_MODES[2].windowsPlan).toBe('saver');
    expect(POWER_MODES[3].windowsPlan).toBe('saver');
  });

  it('inverse-solves monthly kWh accurately for a VND target under EVN 5-tier progressive tariff', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
    };
    const targetVnd = 200000;
    const solvedKwh = solveMonthlyKwhForVndBudget(targetVnd, settings);
    const checkBill = calculatePcElectricityCost(solvedKwh, settings).totalVnd;
    expect(checkBill).toBeCloseTo(targetVnd, 0);
  });

  it('computes even vs adaptive daily caps across exact calendar month days and EVN tier distance', () => {
    const baseSettings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
      billingStartDay: 1,
      budget: {
        ...DEFAULT_BUDGET_SETTINGS,
        monthlyGoalType: 'vnd' as const,
        monthlyGoalVnd: 155000,
        dailyCapStrategy: 'even' as const,
        dailyTimeCapEnabled: true,
        dailyTimeCapHours: 8,
      },
    };

    // Dec 25 (31-day month): even daily cap = 155,000 / 31 = 5,000 VND/day
    const evenDec = computeBudgetProgress({
      monthSpentKwh: 42, // household 150 + 42 = 192 kWh -> 8 kWh away from Tier 3 (200 kWh)!
      monthSpentVnd: 103824,
      todaySpentKwh: 1.5,
      todaySpentVnd: 3708,
      todayActiveSec: 5 * 3600,
      settings: baseSettings,
      now: new Date(2026, 11, 25),
    });
    expect(evenDec.dailyCapVnd).toBeCloseTo(5000, 1);
    expect(evenDec.kwhToNextTier).toBeCloseTo(8, 2);
    expect(evenDec.nextTierLabel).toContain('Bậc 3');
    expect(evenDec.status).toBe('safe');

    // Adaptive strategy on Dec 25: 7 days left (25..31 inclusive), spentBeforeToday = 103824 - 3708 = 100116
    // Remaining budget = 155000 - 100116 = 54884 -> 54884 / 7 = 7840.57 VND/day
    const adaptiveDec = computeBudgetProgress({
      monthSpentKwh: 42,
      monthSpentVnd: 103824,
      todaySpentKwh: 1.5,
      todaySpentVnd: 3708,
      todayActiveSec: 8.5 * 3600, // exceeds 8h daily time cap!
      settings: {
        ...baseSettings,
        budget: { ...baseSettings.budget, dailyCapStrategy: 'adaptive' },
      },
      now: new Date(2026, 11, 25),
    });
    expect(adaptiveDec.dailyCapVnd).toBeCloseTo(54884 / 7, 1);
    expect(adaptiveDec.todayTimePct).toBeGreaterThan(100);
    expect(adaptiveDec.status).toBe('exceeded');
  });

  it('keeps today electricity card safe at 17% and labels time/month cap breaches distinctly', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-6-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
      billingStartDay: 1,
      budget: {
        ...DEFAULT_BUDGET_SETTINGS,
        monthlyGoalType: 'vnd' as const,
        monthlyGoalVnd: 150000,
        dailyCapStrategy: 'adaptive' as const,
        dailyTimeCapEnabled: true,
        dailyTimeCapHours: 9,
      },
    };

    // Exact 2026-12-28 bug repro: today electricity is 17% (safe), active time is 11.19h / 9h (124%)
    const timeExceededOnly = computeBudgetProgress({
      monthSpentKwh: 29.234,
      monthSpentVnd: 75143,
      todaySpentKwh: 1.26,
      todaySpentVnd: 3238,
      todayActiveSec: 11.19 * 3600,
      settings,
      now: new Date(2026, 11, 28),
    });
    expect(timeExceededOnly.status).toBe('exceeded');
    expect(Math.round(timeExceededOnly.todayPct)).toBe(17);

    const card = resolveTodayBudgetCardState(timeExceededOnly, true);
    expect(card.energyStatus).toBe('safe');
    expect(card.badgeLabel).toBe('Vượt giờ dùng');
    expect(card.badgeTone).toBe('danger');
    expect(card.secondaryNote).toContain('9g');

    // Today's electricity actually exceeded -> bar and badge both reflect electricity breach
    const energyExceeded = resolveTodayBudgetCardState(
      { ...timeExceededOnly, todayPct: 108, todayTimePct: 50 },
      true
    );
    expect(energyExceeded.energyStatus).toBe('exceeded');
    expect(energyExceeded.badgeLabel).toBe('Đã vượt');
    expect(energyExceeded.badgeTone).toBe('danger');

    // Monthly goal exceeded while today's cap is still safe -> distinct label, safe today bar
    const monthExceeded = resolveTodayBudgetCardState(
      { ...timeExceededOnly, todayPct: 17, monthPct: 105, todayTimePct: 40 },
      true
    );
    expect(monthExceeded.energyStatus).toBe('safe');
    expect(monthExceeded.badgeLabel).toBe('Vượt kỳ này');
    expect(monthExceeded.badgeTone).toBe('danger');

    // All safe -> no badge
    const allSafe = resolveTodayBudgetCardState(
      { ...timeExceededOnly, todayPct: 17, monthPct: 50, todayTimePct: 40, status: 'safe' },
      true
    );
    expect(allSafe.energyStatus).toBe('safe');
    expect(allSafe.badgeLabel).toBeNull();
    expect(allSafe.secondaryNote).toBeNull();
  });

  it('always protects core Windows/WattPulse processes regardless of user whitelist edits', () => {
    expect(isAppProtected('windows-system', [])).toBe(true);
    expect(isAppProtected('wattpulse', [])).toBe(true);
    expect(isAppProtected('explorer', [])).toBe(true);
    expect(isAppProtected('wallpaper-engine', DEFAULT_POWER_AUTOMATION.protectedAppKeys)).toBe(false);
    expect(isAppProtected('wallpaper-engine', ['wallpaper-engine'])).toBe(true);
  });

  it('deduplicates Windows budget & EVN tier-jump notifications and auto-switches to Eco at 100% daily cap', () => {
    const sent: Array<{ title: string; body: string }> = [];
    const autoModes: string[] = [];
    const engine = new PowerAutomationEngine(
      'nonexistent-sensor.exe',
      { send: (title, body) => sent.push({ title, body }) },
      (mode) => autoModes.push(mode)
    );

    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
      powerAutomation: { ...DEFAULT_POWER_AUTOMATION, activeMode: 'freedom' as const, autoSaverEnabled: false },
      budget: {
        ...DEFAULT_BUDGET_SETTINGS,
        monthlyGoalVnd: 100000,
        dailyCapStrategy: 'even' as const,
        dailyTimeCapEnabled: true,
        dailyTimeCapHours: 4,
        autoEcoOnDailyCap: true,
        notifyEnabled: true,
      },
    };

    const raw: RawSensorTick = {
      ts: new Date(2026, 11, 25, 19, 0, 0).getTime(),
      cpuWatts: 20,
      cpuSensorReal: true,
      cpuUtilPct: 15,
      gpuWatts: 30,
      gpuSensorReal: true,
      gpuUtilPct: 20,
      gpuTempC: 50,
      ramWatts: 4,
      ramUsedGb: 10,
      ramTotalGb: 32,
      diskPct: 1,
      dcInternalWatts: 80,
      displayWatts: 57,
      idleSec: 0,
      userActive: true,
      foregroundAppKey: 'chrome',
      foregroundTitle: 'Chrome',
      components: [],
      apps: [],
    };

    const snap: LiveSnapshot = {
      ts: raw.ts,
      wallWatts: 150,
      dcInternalWatts: 80,
      psuLossWatts: 9,
      psuEfficiency: 0.9,
      displayWatts: 57,
      peripheralWatts: 4,
      categoryWatts: { compute: 50, display: 57, peripheral: 4, system: 39 },
      cpuWatts: 20,
      cpuSensorReal: true,
      cpuUtilPct: 15,
      gpuWatts: 30,
      gpuSensorReal: true,
      gpuUtilPct: 20,
      gpuTempC: 50,
      ramUsedGb: 10,
      ramTotalGb: 32,
      diskPct: 1,
      userActive: true,
      foregroundAppKey: 'chrome',
      foregroundTitle: 'Chrome',
      components: [],
      apps: [],
      todayKwh: 2.0,
      todayCostVnd: 5000, // > 100% of 100k / 31 = 3,225 VND
      todayActiveSec: 5 * 3600, // > 4h time cap
      monthKwh: 43, // 150+43=193 -> 7 kWh to Tier 3!
      monthCostVnd: 85000, // > 80% of 100k
      monthActiveSec: 60 * 3600,
      billingCycleLabel: 'Tháng 12 (từ 01/12)',
      currentRateVndPerKwh: 2472,
    };

    // Tick 1 fires daily100, time100, month80, tier-jump (4 distinct alerts) + autoEco
    engine.processTick(raw, snap, settings, {});
    const countAfterFirst = sent.length;
    expect(countAfterFirst).toBe(4);
    expect(autoModes).toEqual(['eco']);

    // Tick 2 on same day (1s later) must fire ZERO duplicate alerts!
    engine.processTick({ ...raw, ts: raw.ts + 1000 }, snap, settings, {});
    expect(sent.length).toBe(countAfterFirst);

    // Tick 3: 31 minutes later without Dismiss -> repeats all 4 active alerts in Freedom/Balanced (30-min cadence)!
    engine.processTick({ ...raw, ts: raw.ts + 31 * 60_000 }, snap, settings, {});
    expect(sent.length).toBe(countAfterFirst * 2);

    // Dismiss daily100 & time100 permanently -> 31 minutes later only the 2 remaining undismissed alerts repeat!
    engine.dismissAlert('daily100');
    engine.dismissAlert('time100');
    const settingsWithDismiss = {
      ...settings,
      budget: { ...settings.budget, dismissedAlertIds: ['daily100', 'time100'] },
    };
    engine.processTick({ ...raw, ts: raw.ts + 62 * 60_000 }, snap, settingsWithDismiss, {});
    expect(sent.length).toBe(countAfterFirst * 2 + 2);
  });

  it('shortens reminder intervals automatically in higher saving modes (Eco 20m/15m, Ultra 15m/10m)', () => {
    const sent: Array<{ alertId?: string; reminderMin?: number }> = [];
    const engine = new PowerAutomationEngine(
      'nonexistent-sensor.exe',
      {
        send: (_title, _body, opts) => {
          sent.push({ alertId: opts?.alertId, reminderMin: opts?.reminderIntervalMin });
        },
      }
    );

    const ultraSettings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'fixed' as const,
      fixedRateVnd: 3000,
      powerAutomation: { ...DEFAULT_POWER_AUTOMATION, activeMode: 'ultra' as const, autoSaverEnabled: false },
      budget: {
        ...DEFAULT_BUDGET_SETTINGS,
        monthlyGoalVnd: 100000,
        dailyCapStrategy: 'even' as const,
        dailyTimeCapEnabled: false,
        autoEcoOnDailyCap: false,
        notifyEnabled: true,
        notifyDaily80: false,
        notifyDaily100: true,
        notifyMonthlyAndTier: false,
      },
    };

    const t0 = new Date(2026, 11, 25, 19, 0, 0).getTime();
    const raw: RawSensorTick = {
      ts: t0,
      cpuWatts: 15,
      cpuSensorReal: true,
      cpuUtilPct: 10,
      gpuWatts: 20,
      gpuSensorReal: true,
      gpuUtilPct: 12,
      gpuTempC: 45,
      ramWatts: 4,
      ramUsedGb: 10,
      ramTotalGb: 32,
      diskPct: 1,
      dcInternalWatts: 60,
      displayWatts: 48,
      idleSec: 0,
      userActive: true,
      foregroundAppKey: 'chrome',
      foregroundTitle: 'Chrome',
      components: [],
      apps: [],
    };
    const snap: LiveSnapshot = {
      ts: t0,
      wallWatts: 115,
      dcInternalWatts: 60,
      psuLossWatts: 7,
      psuEfficiency: 0.9,
      displayWatts: 48,
      peripheralWatts: 4,
      categoryWatts: { compute: 35, display: 48, peripheral: 4, system: 28 },
      cpuWatts: 15,
      cpuSensorReal: true,
      cpuUtilPct: 10,
      gpuWatts: 20,
      gpuSensorReal: true,
      gpuUtilPct: 12,
      gpuTempC: 45,
      ramUsedGb: 10,
      ramTotalGb: 32,
      diskPct: 1,
      userActive: true,
      foregroundAppKey: 'chrome',
      foregroundTitle: 'Chrome',
      components: [],
      apps: [],
      todayKwh: 2.0,
      todayCostVnd: 5000, // critical daily100 exceeded
      todayActiveSec: 3600,
      monthKwh: 10,
      monthCostVnd: 30000,
      monthActiveSec: 10000,
      billingCycleLabel: 'Tháng 12 (từ 01/12)',
      currentRateVndPerKwh: 3000,
    };

    // Ultra critical alert uses 10-min reminder interval
    engine.processTick(raw, snap, ultraSettings, {});
    expect(sent).toHaveLength(1);
    expect(sent[0].alertId).toBe('daily100');
    expect(sent[0].reminderMin).toBe(10);

    // 9 min later -> no repeat yet
    engine.processTick({ ...raw, ts: t0 + 9 * 60_000 }, snap, ultraSettings, {});
    expect(sent).toHaveLength(1);

    // 11 min later without Dismiss -> repeats!
    engine.processTick({ ...raw, ts: t0 + 11 * 60_000 }, snap, ultraSettings, {});
    expect(sent).toHaveLength(2);
  });

  it('resolves dynamic target refresh rates cleanly across arbitrary monitor capabilities (60Hz to 360Hz)', () => {
    expect(resolveModeTargetHz('freedom', [60, 120, 144, 180])).toBe(180);
    expect(resolveModeTargetHz('balanced', [60, 120, 144, 180])).toBe(120);
    expect(resolveModeTargetHz('eco', [60, 120, 144, 180])).toBe(60);

    expect(resolveModeTargetHz('freedom', [60, 100, 144])).toBe(144);
    expect(resolveModeTargetHz('balanced', [60, 100, 144])).toBe(100);
    expect(resolveModeTargetHz('eco', [60, 100, 144])).toBe(60);

    expect(resolveModeTargetHz('freedom', [60, 120, 240, 360])).toBe(360);
    expect(resolveModeTargetHz('balanced', [60, 120, 240, 360])).toBe(120);

    expect(resolveModeTargetHz('freedom', [60, 75])).toBe(75);
    expect(resolveModeTargetHz('balanced', [60, 75])).toBe(75);
    expect(resolveModeTargetHz('eco', [60, 75])).toBe(60);
  });

  it('computes load-dependent 80 Plus PSU efficiency curve (lower at deep idle, peak around 40-50%)', () => {
    const idleEff = computePsuEfficiencyAtLoad(0.9, 30, 650);
    const midEff = computePsuEfficiencyAtLoad(0.9, 280, 650);
    const fullEff = computePsuEfficiencyAtLoad(0.9, 620, 650);

    expect(idleEff).toBeLessThan(midEff);
    expect(midEff).toBeCloseTo(0.9, 2);
    expect(fullEff).toBeLessThan(midEff);
    expect(idleEff).toBeGreaterThan(0.82);
  });

  it('cancels active Auto-Boost immediately on manual balanced selection and stays balanced until game closes', async () => {
    const engine = new PowerAutomationEngine('nonexistent-sensor.exe', { send: () => {} });
    const settings = {
      ...DEFAULT_SETTINGS,
      powerAutomation: { ...DEFAULT_POWER_AUTOMATION, activeMode: 'balanced' as const, autoGameBoost: true },
    };
    const t0 = new Date(2026, 11, 26, 12, 15, 0).getTime();
    const gameRaw: RawSensorTick = {
      ts: t0,
      cpuWatts: 45,
      cpuSensorReal: true,
      cpuUtilPct: 40,
      gpuWatts: 120,
      gpuSensorReal: true,
      gpuUtilPct: 80,
      gpuTempC: 65,
      ramWatts: 6,
      ramUsedGb: 16,
      ramTotalGb: 32,
      diskPct: 2,
      dcInternalWatts: 180,
      displayWatts: 48,
      idleSec: 0,
      userActive: true,
      isFullscreenApp: true,
      foregroundAppKey: 'zenless-zone-zero',
      foregroundTitle: 'Zenless Zone Zero',
      components: [],
      apps: [],
    };
    const snap: LiveSnapshot = {
      ts: t0,
      wallWatts: 250,
      dcInternalWatts: 180,
      psuLossWatts: 18,
      psuEfficiency: 0.9,
      displayWatts: 48,
      peripheralWatts: 4,
      categoryWatts: { compute: 165, display: 48, peripheral: 4, system: 33 },
      cpuWatts: 45,
      cpuSensorReal: true,
      cpuUtilPct: 40,
      gpuWatts: 120,
      gpuSensorReal: true,
      gpuUtilPct: 80,
      gpuTempC: 65,
      ramUsedGb: 16,
      ramTotalGb: 32,
      diskPct: 2,
      userActive: true,
      foregroundAppKey: 'zenless-zone-zero',
      foregroundTitle: 'Zenless Zone Zero',
      components: [],
      apps: [],
      todayKwh: 0.5,
      todayCostVnd: 1200,
      todayActiveSec: 3600,
      monthKwh: 20,
      monthCostVnd: 50000,
      monthActiveSec: 36000,
      billingCycleLabel: 'Tháng 12',
      currentRateVndPerKwh: 2570,
    };

    const r1 = engine.processTick(gameRaw, snap, settings, {});
    expect(r1.automation.gameBoostActive).toBe(true);
    expect(r1.automation.effectiveMode).toBe('freedom');

    // User manually clicks Balanced -> cancels Auto-Boost immediately
    await engine.applyMode('balanced', settings);
    const r2 = engine.processTick({ ...gameRaw, ts: t0 + 2000 }, snap, settings, {});
    expect(r2.automation.gameBoostActive).toBe(false);
    expect(r2.automation.effectiveMode).toBe('balanced');

    // Game closes -> next game session can Auto-Boost again
    engine.processTick({ ...gameRaw, ts: t0 + 4000, isFullscreenApp: false, gpuUtilPct: 5, gpuWatts: 15 }, snap, settings, {});
    const r3 = engine.processTick({ ...gameRaw, ts: t0 + 6000 }, snap, settings, {});
    expect(r3.automation.gameBoostActive).toBe(true);
    expect(r3.automation.effectiveMode).toBe('freedom');
  });

  it('computes exact kWh percentage when monthlyGoalType is kwh under progressive EVN tiers', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      householdBaselineKwh: 0,
      vatPercent: 8,
      budget: {
        ...DEFAULT_BUDGET_SETTINGS,
        enabled: true,
        monthlyGoalType: 'kwh' as const,
        monthlyGoalKwh: 200,
        dailyCapStrategy: 'even' as const,
      },
    };
    const spent100Vnd = calculatePcElectricityCost(100, settings).totalVnd;
    const prog = computeBudgetProgress({
      monthSpentKwh: 100,
      monthSpentVnd: spent100Vnd,
      todaySpentKwh: 5,
      todaySpentVnd: spent100Vnd * 0.05,
      todayActiveSec: 3600,
      settings,
      now: new Date(2026, 11, 15, 12, 0),
    });
    expect(prog.monthPct).toBeCloseTo(50, 2);
  });
});
