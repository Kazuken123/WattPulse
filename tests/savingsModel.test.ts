import { describe, expect, it } from 'vitest';
import {
  classifyWorkloadBucket,
  computeHistoricalBeforeAfter,
  createEmptyBaselineProfile,
  evaluateTickSavings,
  observeBaselineSample,
} from '../src/lib/savingsModel';
import type { DayRecord } from '../src/types/telemetry';

describe('Workload-normalized counterfactual savings model', () => {
  it('separates ZZZ Idle Menu from ZZZ Boss Combat into distinct workload buckets', () => {
    const zzzIdleMenu = classifyWorkloadBucket({
      cpuUtilPct: 14,
      gpuUtilPct: 30,
      userActive: true,
      foregroundAppKey: 'zenless-zone-zero',
    });
    const zzzCombat = classifyWorkloadBucket({
      cpuUtilPct: 48,
      gpuUtilPct: 92,
      userActive: true,
      foregroundAppKey: 'zenless-zone-zero',
    });
    const desktopLight = classifyWorkloadBucket({
      cpuUtilPct: 10,
      gpuUtilPct: 8,
      userActive: true,
      foregroundAppKey: 'opera',
    });
    const afk = classifyWorkloadBucket({
      cpuUtilPct: 3,
      gpuUtilPct: 2,
      userActive: false,
      foregroundAppKey: 'explorer',
    });

    expect(zzzIdleMenu).toBe('game-menu-idle');
    expect(zzzCombat).toBe('game-heavy');
    expect(desktopLight).toBe('desktop-light');
    expect(afk).toBe('afk-idle');
  });

  it('reports strictly 0 W saved in Freedom mode (or Auto-Game-Boost) at max Hz with monitor ON and no throttled apps', () => {
    const profile = createEmptyBaselineProfile('2026-12-25');
    const res = evaluateTickSavings({
      actualWallWatts: 255,
      cpuWatts: 48,
      gpuWatts: 132,
      displayWatts: 57,
      cpuUtilPct: 50,
      gpuUtilPct: 94,
      userActive: true,
      foregroundAppKey: 'zenless-zone-zero',
      psuEfficiency: 0.9,
      effectiveMode: 'freedom',
      activePowerPlan: 'high',
      currentRefreshHz: 180,
      maxRefreshHz: 180,
      monitorOffBySaver: false,
      expectedMonitorOnWatts: 57,
      mitigatedApps: [],
      profile,
    });

    expect(res.savedWattsTotal).toBe(0);
    expect(res.calibrationSource).toBe('at-baseline');
    expect(res.baselineWallWatts).toBe(255);
  });

  it('compares ZZZ Idle Menu ONLY against calibrated ZZZ Idle Menu baseline (never inflated by ZZZ Combat baseline)', () => {
    const profile = createEmptyBaselineProfile('2026-12-25');

    // Feed 10 real Freedom 180Hz samples of ZZZ Boss Combat (~275 W)
    for (let i = 0; i < 10; i++) {
      observeBaselineSample(profile, 'game-heavy', 'zenless-zone-zero', {
        wallWatts: 275,
        cpuWatts: 52,
        gpuWatts: 138,
        displayWatts: 57,
        cpuUtilPct: 50,
        gpuUtilPct: 94,
        ts: 1000 + i * 1000,
      });
    }

    // Feed 10 real Freedom 180Hz samples of ZZZ Idle Menu (~190 W at 32% GPU)
    for (let i = 0; i < 10; i++) {
      observeBaselineSample(profile, 'game-menu-idle', 'zenless-zone-zero', {
        wallWatts: 190,
        cpuWatts: 22,
        gpuWatts: 82,
        displayWatts: 57,
        cpuUtilPct: 16,
        gpuUtilPct: 32,
        ts: 20000 + i * 1000,
      });
    }

    // Now user is in ZZZ Idle Menu (same 32% GPU, 16% CPU) under Eco 60Hz mode drawing 162 W!
    // Must compare against 190 W (ZZZ menu baseline -> 28 W saved), NOT 275 W (ZZZ combat -> fake 113 W)!
    const res = evaluateTickSavings({
      actualWallWatts: 162,
      cpuWatts: 17,
      gpuWatts: 68,
      displayWatts: 48.3,
      cpuUtilPct: 16,
      gpuUtilPct: 32,
      userActive: true,
      foregroundAppKey: 'zenless-zone-zero',
      psuEfficiency: 0.9,
      effectiveMode: 'eco',
      activePowerPlan: 'saver',
      currentRefreshHz: 60,
      maxRefreshHz: 180,
      monitorOffBySaver: false,
      expectedMonitorOnWatts: 57,
      mitigatedApps: [],
      profile,
    });

    expect(res.bucketId).toBe('game-menu-idle');
    expect(res.calibrationSource).toBe('app-bucket-calibrated');
    expect(res.savedWattsTotal).toBeCloseTo(28, 0);
    expect(res.baselineWallWatts).toBeCloseTo(190, 0);
  });

  it('credits real measured pre-vs-live delta for frozen background apps and AFK monitor-off without double counting', () => {
    const profile = createEmptyBaselineProfile('2026-12-25');

    // Wallpaper Engine was burning 32W before freeze, now 0.2W -> 31.8W real delta; Monitor off -> 56.5W delta
    const res = evaluateTickSavings({
      actualWallWatts: 72,
      cpuWatts: 12,
      gpuWatts: 14,
      displayWatts: 0.5,
      cpuUtilPct: 6,
      gpuUtilPct: 4,
      userActive: false,
      foregroundAppKey: 'explorer',
      psuEfficiency: 0.9,
      effectiveMode: 'eco',
      activePowerPlan: 'saver',
      currentRefreshHz: 60,
      maxRefreshHz: 180,
      monitorOffBySaver: true,
      expectedMonitorOnWatts: 57,
      mitigatedApps: [{ preWatts: 32, liveWatts: 0.2, kind: 'freeze' }],
      profile,
    });

    expect(res.monitorOffWatts).toBeCloseTo(56.5, 1);
    expect(res.appMitigationWatts).toBeCloseTo(31.8, 1);
    expect(res.savedWattsTotal).toBeCloseTo(
      res.monitorOffWatts + res.appMitigationWatts + res.modeAndHzWatts,
      1
    );
  });

  it('computes honest before-vs-after historical average watts comparison from DayRecords', () => {
    const mkDay = (date: string, avgW: number, kwh: number, source: DayRecord['source']): DayRecord => {
      const activeSec = Math.round((kwh * 3_600_000) / avgW);
      return {
        date,
        kwh,
        activeSec,
        totalTrackedSec: activeSec,
        samples: 1000,
        sumWatts: avgW * 1000,
        peakWatts: avgW + 40,
        categoryKwh: { compute: kwh * 0.4, display: kwh * 0.35, peripheral: kwh * 0.05, system: kwh * 0.2 },
        hours: [],
        apps: {},
        source,
      };
    };

    const comp = computeHistoricalBeforeAfter(
      [
        mkDay('2026-12-20', 165, 2.0, 'srum-taskmgr'),
        mkDay('2026-12-21', 159, 1.9, 'srum-taskmgr'),
        mkDay('2026-12-25', 142, 1.5, 'mixed'),
      ],
      '2026-12-25'
    );

    expect(comp.hasPreSetupData).toBe(true);
    expect(comp.preSetupDays).toBe(2);
    expect(comp.preSetupAvgWatts).toBeCloseTo(162, 0);
    expect(comp.postSetupDays).toBe(1);
    expect(comp.postSetupAvgWatts).toBeCloseTo(142, 0);
    expect(comp.wattDelta).toBeCloseTo(20, 0);
  });

  it('rejects >2500W spike telemetry in baseline and avoids phantom savings comparing CPU build vs GPU game', () => {
    const profile = createEmptyBaselineProfile();
    observeBaselineSample(profile, 'game-heavy', 'zenless-zone-zero', {
      wallWatts: 1_636_723.6,
      cpuWatts: 40,
      gpuWatts: 1_422_000,
      displayWatts: 48,
      cpuUtilPct: 25,
      gpuUtilPct: 95,
      ts: 1000,
    });
    expect(profile.buckets['game-heavy']).toBeUndefined();

    for (let i = 0; i < 10; i++) {
      observeBaselineSample(profile, 'game-heavy', undefined, {
        wallWatts: 275,
        cpuWatts: 35,
        gpuWatts: 140,
        displayWatts: 48,
        cpuUtilPct: 21,
        gpuUtilPct: 97,
        ts: 2000 + i * 1000,
      });
    }

    const res = evaluateTickSavings({
      actualWallWatts: 172,
      cpuWatts: 65,
      gpuWatts: 18,
      displayWatts: 48,
      cpuUtilPct: 88,
      gpuUtilPct: 12,
      userActive: true,
      foregroundAppKey: 'antigravity',
      psuEfficiency: 0.88,
      effectiveMode: 'balanced',
      activePowerPlan: 'balanced',
      currentRefreshHz: 180,
      maxRefreshHz: 180,
      monitorOffBySaver: false,
      expectedMonitorOnWatts: 48,
      mitigatedApps: [],
      profile,
    });

    expect(res.calibrationSource).toBe('sensor-component');
    expect(res.savedWattsTotal).toBeLessThan(10);
  });
});
