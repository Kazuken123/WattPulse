import { describe, expect, it } from 'vitest';
import * as fc from 'fast-check';
import type { ComputeProcessSample } from '../src/types/telemetry';
import {
  activeAvgWatts,
  computeLaptopSleepWallKwh,
  computeLiveTickEncroachment,
  reconcileHourBucketSleepAndActive,
  reconcileSmartPlugSleepGap,
  resolveSleepWallPower,
  smartPlugSleepSanityBounds,
  splitSleepCategoryKwh,
  type PlugCounterKind,
  type SleepState,
} from '../src/lib/sleepEnergy';
import parityVectors from './fixtures/math-parity-vectors.json';
import { projectTemperature, thermalBounds } from '../src/lib/thermalChart';
import { evaluateSystemKeepAwake, systemKeepAwakeEnabled, type SystemKeepAwakeState } from '../src/lib/systemKeepAwake';
import {
  DEFAULT_SETTINGS,
  EVN_5_TIER_2026,
  EVN_6_TIER_LEGACY,
  calculatePcElectricityCost,
  calculateProgressiveBill,
  computeForecast,
  getCurrentBillingCycle,
  getDaysInMonth,
  getMarginalRateVndPerKwh,
  isLeapYear,
  kwhToVnd,
} from '../src/lib/tariff';
import {
  computeBudgetProgress,
  computePsuEfficiencyAtLoad,
  estimateMonthlyVndForWatts,
  resolveModeTargetHz,
  resolveTodayBudgetCardState,
  solveMonthlyKwhForVndBudget,
} from '../src/lib/powerModes';
import { computeAppWallReconciliation } from '../src/lib/appCategories';
import { computeHardwarePeriodBreakdown } from '../src/lib/hardwareBreakdown';
import { allocateLargestRemainder } from '../src/lib/format';
import {
  classifyWorkloadBucket,
  createEmptyBaselineProfile,
  evaluateTickSavings,
  observeBaselineSample,
} from '../src/lib/savingsModel';
import {
  buildCalendarWeekSummary,
  buildMonthCalendarGrid,
  getMondayOfWeek,
  shiftDateKey,
} from '../src/lib/dailyHistory';
import { computeCompanyCostVnd } from '../enterprise/server/src/tariff';
import type { AppSettings, TariffMode } from '../src/types/telemetry';

const makeSettings = (
  tariffMode: TariffMode,
  householdBaselineKwh: number,
  vatPercent: number,
  fixedRateVnd = 3500
): AppSettings => ({
  ...DEFAULT_SETTINGS,
  tariffMode,
  householdBaselineKwh,
  vatPercent,
  fixedRateVnd,
});

describe('Thermal chart projection', () => {
  it('matches native time and temperature coordinates', () => {
    for (const v of parityVectors.thermalChartVectors) {
      const limits = thermalBounds([{ ts: 1, cpuC: v.c, gpuC: null }]);
      expect(limits).toEqual(v.limits);
      const p = projectTemperature(v.ageMs, v.c, limits);
      expect(p.x).toBeCloseTo(v.x, 12);
      expect(p.y).toBeCloseTo(v.y, 12);
    }
  });

  it('contains both channels and recovers the original age and reading', () => {
    const temp = fc.integer({ min: 10, max: 1300 }).map(n => n / 10);
    fc.assert(fc.property(temp, temp, fc.integer({ min: 0, max: 60_000 }), (cpuC, gpuC, age) => {
      const limits = thermalBounds([{ ts: 1, cpuC, gpuC }]);
      const [low, high] = limits;
      expect(high - low).toBeGreaterThanOrEqual(80);
      for (const c of [cpuC, gpuC]) {
        const { x, y } = projectTemperature(age, c, limits);
        expect(x >= 0 && x <= 1 && y >= 0 && y <= 1).toBe(true);
        expect((1 - x) * 60_000).toBeCloseTo(age, 9);
        expect(high - y * (high - low)).toBeCloseTo(c, 12);
      }
    }));
  });
});

describe('System keep-awake policy', () => {
  type Vector = {
    name: string;
    ticks: {
      ms: number;
      enabled?: boolean;
      optIn?: boolean;
      dryRun?: boolean;
      samples?: (Pick<ComputeProcessSample, 'pid' | 'exeName'> & Partial<ComputeProcessSample>)[];
      leaseMs: number;
    }[];
  };
  const vectors: Vector[] = parityVectors.systemKeepAwakeVectors;
  it.each(vectors)('$name', ({ ticks }) => {
    let state: SystemKeepAwakeState | null = null;
    for (const tick of ticks) {
      const policy = systemKeepAwakeEnabled({
        enabled: tick.enabled ?? true,
        keepSystemAwakeForCompute: tick.optIn ?? false,
        dryRun: tick.dryRun ?? false,
      });
      const samples = tick.samples?.map(sample => ({
        pid: sample.pid,
        exeName: sample.exeName,
        creationFiletime: sample.creationFiletime,
        cpuPct: sample.cpuPct ?? 0,
        gpuComputePct: sample.gpuComputePct ?? 0,
        gpuEncodePct: sample.gpuEncodePct ?? 0,
      })) ?? [];
      const result = evaluateSystemKeepAwake(state, policy, tick.ms, samples);
      expect(result.leaseMs, `tick ${tick.ms}`).toBe(tick.leaseMs);
      state = result.state;
    }
  });

  it('bounds the lease and requires an unbroken chain of fresh samples', () => {
    fc.assert(fc.property(
      fc.integer({ min: -1_000, max: 6_000 }),
      fc.integer({ min: 1_000, max: 5_000 }),
      fc.double({ min: -200, max: 200, noNaN: false }),
      fc.boolean(),
      (gap, nextGap, cpuPct, enabled) => {
        const process = {
          pid: 4, exeName: 'ollama.exe', creationFiletime: '01dc7c304d7cc001',
          cpuPct, gpuComputePct: 0, gpuEncodePct: 0,
        };
        const start = evaluateSystemKeepAwake(null, true, 10_000, [process]);
        expect(start.leaseMs).toBe(0);
        const sustained = evaluateSystemKeepAwake(start.state, enabled, 10_000 + gap, [process]);
        const valid = enabled && gap >= 1_000 && gap <= 5_000 && cpuPct >= 8 && cpuPct <= 100;
        expect(sustained.leaseMs).toBe(valid ? 5_000 : 0);
        const grace = evaluateSystemKeepAwake(sustained.state, enabled, 10_000 + gap + nextGap, []);
        expect(grace.leaseMs).toBe(valid ? 5_000 : 0);
      },
    ));
  });
});

describe('Property-Based Math Verification (fast-check)', () => {
  const kwhArb = fc.double({ min: 0, max: 5000, noNaN: true, noDefaultInfinity: true });
  const vatArb = fc.double({ min: 0, max: 25, noNaN: true, noDefaultInfinity: true });
  const modeArb = fc.constantFrom<TariffMode>('evn-5-tier', 'evn-6-tier', 'fixed');

  it('Tariff: MarginalBill(b, x) === Bill(b+x) - Bill(b) and breakdown sums identically to totalVnd', () => {
    fc.assert(
      fc.property(
        fc.constantFrom<TariffMode>('evn-5-tier', 'evn-6-tier'),
        kwhArb,
        kwhArb,
        vatArb,
        (mode, baseline, pcKwh, vat) => {
          const tiers = mode === 'evn-6-tier' ? EVN_6_TIER_LEGACY : EVN_5_TIER_2026;
          const settings = makeSettings(mode, baseline, vat);
          const marginal = calculatePcElectricityCost(pcKwh, settings);
          const full = calculateProgressiveBill(baseline + pcKwh, tiers, vat);
          const base = calculateProgressiveBill(baseline, tiers, vat);

          expect(marginal.totalVnd).toBeCloseTo(full.totalVnd - base.totalVnd, 4);
          expect(marginal.preVatVnd + marginal.vatVnd).toBeCloseTo(marginal.totalVnd, 4);

          const breakdownKwh = marginal.breakdown.reduce((s, b) => s + b.kwh, 0);
          const breakdownCost = marginal.breakdown.reduce((s, b) => s + b.costVnd, 0);
          expect(breakdownKwh).toBeCloseTo(pcKwh, 6);
          expect(breakdownCost).toBeCloseTo(marginal.totalVnd, 4);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Tariff: strict monotonicity, telescoping additivity, and effective rate bounds', () => {
    fc.assert(
      fc.property(
        modeArb,
        kwhArb,
        kwhArb,
        fc.double({ min: 0.001, max: 2000, noNaN: true, noDefaultInfinity: true }),
        vatArb,
        (mode, baseline, x1, dx, vat) => {
          const settings = makeSettings(mode, baseline, vat, 3500);
          const b1 = calculatePcElectricityCost(x1, settings);
          const b2 = calculatePcElectricityCost(x1 + dx, settings);

          expect(b1.totalVnd).toBeGreaterThanOrEqual(0);
          expect(b2.totalVnd).toBeGreaterThan(b1.totalVnd);

          // Telescoping conservation
          const nextSettings = makeSettings(mode, baseline + x1, vat, 3500);
          const bStep = calculatePcElectricityCost(dx, nextSettings);
          expect(b1.totalVnd + bStep.totalVnd).toBeCloseTo(b2.totalVnd, 4);

          // Marginal rate is non-decreasing with consumption
          const r1 = getMarginalRateVndPerKwh(x1, settings);
          const r2 = getMarginalRateVndPerKwh(x1 + dx, settings);
          expect(r2).toBeGreaterThanOrEqual(r1 - 1e-9);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Budget Inverse: calculatePcElectricityCost(solveMonthlyKwhForVndBudget(V)) === V for ALL V >= 0 (including >3000 kWh)', () => {
    fc.assert(
      fc.property(
        modeArb,
        kwhArb,
        fc.double({ min: 0, max: 50_000_000, noNaN: true, noDefaultInfinity: true }),
        vatArb,
        (mode, baseline, targetVnd, vat) => {
          const settings = makeSettings(mode, baseline, vat, 3500);
          const solvedKwh = solveMonthlyKwhForVndBudget(targetVnd, settings);
          expect(Number.isFinite(solvedKwh)).toBe(true);
          expect(solvedKwh).toBeGreaterThanOrEqual(0);

          const bill = calculatePcElectricityCost(solvedKwh, settings);
          expect(bill.totalVnd).toBeCloseTo(targetVnd, 3);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Enterprise Server Tariff matches Frontend/Rust EVN 5-tier & 6-tier tables exactly (within 1 VND rounding)', () => {
    fc.assert(
      fc.property(
        fc.constantFrom<'evn-5-tier' | 'evn-6-tier'>('evn-5-tier', 'evn-6-tier'),
        kwhArb,
        vatArb,
        (mode, kwh, vat) => {
          const frontendBill = calculatePcElectricityCost(kwh, makeSettings(mode, 0, vat));
          const serverCost = computeCompanyCostVnd(kwh, {
            tariffMode: mode,
            fixedRateVnd: 3500,
            vatPercent: vat,
            telemetryIntervalSec: 60,
            privacyTier: 'tier1_energy_only',
            lockEmployeeSettings: true,
            requireAdminToUnenroll: true,
            offlineAlertMinutes: 15,
            updatedAt: 0,
          });
          expect(serverCost).toBe(Math.round(frontendBill.totalVnd));
        }
      ),
      { numRuns: 200 }
    );
  });

  it('PSU Efficiency Curve: bounded in [0.72, 0.96], finite, and wall power > DC power', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0.5, max: 1.0, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 1, max: 1500, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 250, max: 2000, noNaN: true, noDefaultInfinity: true }),
        (ratedEff, dcWatts, psuRated) => {
          const eff = computePsuEfficiencyAtLoad(ratedEff, dcWatts, psuRated);
          expect(Number.isFinite(eff)).toBe(true);
          expect(eff).toBeGreaterThanOrEqual(0.72);
          expect(eff).toBeLessThanOrEqual(0.96);
          expect(dcWatts / eff).toBeGreaterThan(dcWatts);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Adaptive Daily Budget: spentBeforeToday + remDays * dailyCap === max(monthlyGoal, spentBeforeToday)', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 1000, max: 5_000_000, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 6_000_000, noNaN: true, noDefaultInfinity: true }),
        fc.integer({ min: 1, max: 28 }),
        fc.integer({ min: 1, max: 28 }),
        (goalVnd, spentBefore, startDay, dayOfMonth) => {
          const settings: AppSettings = {
            ...DEFAULT_SETTINGS,
            billingStartDay: startDay,
            budget: {
              ...DEFAULT_SETTINGS.budget,
              monthlyGoalType: 'vnd',
              monthlyGoalVnd: goalVnd,
              dailyCapStrategy: 'adaptive',
            },
          };
          const now = new Date(2026, 11, dayOfMonth);
          const cycle = getCurrentBillingCycle(now, startDay);
          const remDays = Math.max(1, cycle.daysInCycle - cycle.daysElapsed + 1);
          const progress = computeBudgetProgress({
            monthSpentKwh: 10,
            monthSpentVnd: spentBefore,
            todaySpentKwh: 0,
            todaySpentVnd: 0,
            todayActiveSec: 0,
            settings,
            now,
          });

          expect(progress.dailyCapVnd).toBeGreaterThanOrEqual(0);
          expect(spentBefore + remDays * progress.dailyCapVnd).toBeCloseTo(
            Math.max(goalVnd, spentBefore),
            3
          );
        }
      ),
      { numRuns: 200 }
    );
  });

  it('Savings Model: 3-lever decomposition is non-negative and sums identically to savedWattsTotal', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 25, max: 800, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 5, max: 250, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 120, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 100, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 100, noNaN: true, noDefaultInfinity: true }),
        fc.boolean(),
        fc.constantFrom<'freedom' | 'balanced' | 'eco' | 'ultra'>('freedom', 'balanced', 'eco', 'ultra'),
        fc.constantFrom<'high' | 'balanced' | 'saver'>('high', 'balanced', 'saver'),
        fc.constantFrom(60, 75, 120, 144, 180, 240, 360),
        fc.boolean(),
        fc.double({ min: 0, max: 80, noNaN: true, noDefaultInfinity: true }),
        (
          wallW,
          cpuW,
          displayW,
          cpuPct,
          gpuPct,
          userActive,
          mode,
          plan,
          maxHz,
          monOff,
          mitigatedPreW
        ) => {
          const profile = createEmptyBaselineProfile('2026-12-01');
          const curHz = mode === 'freedom' ? maxHz : 60;
          const res = evaluateTickSavings({
            actualWallWatts: wallW,
            cpuWatts: cpuW,
            gpuWatts: Math.max(0, wallW - cpuW - displayW),
            displayWatts: displayW,
            cpuUtilPct: cpuPct,
            gpuUtilPct: gpuPct,
            userActive,
            psuEfficiency: 0.9,
            effectiveMode: mode,
            activePowerPlan: plan,
            currentRefreshHz: curHz,
            maxRefreshHz: maxHz,
            monitorOffBySaver: monOff,
            expectedMonitorOnWatts: 48,
            mitigatedApps:
              mitigatedPreW > 1 ? [{ preWatts: mitigatedPreW, liveWatts: 0.5, kind: 'eco' }] : [],
            profile,
          });

          expect(res.savedWattsTotal).toBeGreaterThanOrEqual(0);
          expect(res.modeAndHzWatts).toBeGreaterThanOrEqual(0);
          expect(res.appMitigationWatts).toBeGreaterThanOrEqual(0);
          expect(res.monitorOffWatts).toBeGreaterThanOrEqual(0);

          // Exact 0.1 W conservation — zero rounding drift
          const partSum =
            Math.round((res.monitorOffWatts + res.appMitigationWatts + res.modeAndHzWatts) * 10) /
            10;
          expect(partSum).toBe(res.savedWattsTotal);
          expect(res.baselineWallWatts).toBeGreaterThanOrEqual(Math.round(wallW * 10) / 10 - 0.1);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Savings EWMA Baseline: stays strictly inside [min(samples), max(samples)]', () => {
    fc.assert(
      fc.property(
        fc.array(fc.double({ min: 25, max: 600, noNaN: true, noDefaultInfinity: true }), {
          minLength: 1,
          maxLength: 60,
        }),
        (samples) => {
          const profile = createEmptyBaselineProfile();
          samples.forEach((w, i) => {
            observeBaselineSample(profile, 'desktop-light', 'vscode', {
              wallWatts: w,
              cpuWatts: w * 0.3,
              gpuWatts: w * 0.2,
              displayWatts: 35,
              cpuUtilPct: 12,
              gpuUtilPct: 8,
              ts: 1000 + i * 1000,
            });
          });
          const stats = profile.buckets['desktop-light']!;
          const minW = Math.min(...samples);
          const maxW = Math.max(...samples);
          expect(stats.samples).toBe(samples.length);
          expect(stats.avgWallWatts).toBeGreaterThanOrEqual(minW - 1e-6);
          expect(stats.avgWallWatts).toBeLessThanOrEqual(maxW + 1e-6);
        }
      ),
      { numRuns: 150 }
    );
  });

  it('Calendar & Billing Cycle: daysElapsed + daysRemaining === daysInCycle and calendar grid invariants hold', () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 2020, max: 2035 }),
        fc.integer({ min: 0, max: 11 }),
        fc.integer({ min: 1, max: 28 }),
        fc.integer({ min: 1, max: 28 }),
        (year, month0, day, startDay) => {
          const now = new Date(year, month0, day);
          const cycle = getCurrentBillingCycle(now, startDay);
          expect(cycle.daysInCycle).toBeGreaterThanOrEqual(28);
          expect(cycle.daysInCycle).toBeLessThanOrEqual(31);
          expect(cycle.daysElapsed + cycle.daysRemaining).toBe(cycle.daysInCycle);
          expect(cycle.dateKeys.length).toBe(cycle.daysInCycle);

          const expectedYearDays = isLeapYear(year) ? 366 : 365;
          let sumMonthDays = 0;
          for (let m = 0; m < 12; m++) sumMonthDays += getDaysInMonth(year, m);
          expect(sumMonthDays).toBe(expectedYearDays);

          const grid = buildMonthCalendarGrid({
            year,
            monthIndex0: month0,
            todayKey: `${year}-${String(month0 + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`,
            days: [],
            effectiveRateVndPerKwh: 2500,
          });
          expect(grid.length % 7).toBe(0);
          expect(grid.filter((c) => c.inCurrentMonth).length).toBe(getDaysInMonth(year, month0));
        }
      ),
      { numRuns: 150 }
    );
  });

  it('Forecast: projectedMonthlyKwh >= actualMonthKwh and yearly kWh === avgDailyKwh * daysInYear', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 10, max: 500, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 300, noNaN: true, noDefaultInfinity: true }),
        fc.integer({ min: 1, max: 28 }),
        (watts, actualMonthKwh, day) => {
          const now = new Date(2026, 11, day, 14, 30);
          const f = computeForecast({
            completedDays: [],
            todayKwh: Math.min(actualMonthKwh, 1.5),
            todayActiveSec: 3600,
            todayAvgWatts: watts,
            liveWallWatts: watts,
            settings: DEFAULT_SETTINGS,
            now,
            actualMonthKwh,
          });

          expect(f.projectedMonthlyKwh).toBeGreaterThanOrEqual(actualMonthKwh - 1e-9);
          expect(f.projectedRemainingKwh).toBeGreaterThanOrEqual(0);
          expect(f.projectedRemainingCostVnd).toBeGreaterThanOrEqual(0);
          expect(f.projectedYearlyKwh).toBeCloseTo(f.avgDailyKwh * f.daysInYear, 6);
          expect(kwhToVnd(f.avgDailyKwh, 2500)).toBeGreaterThanOrEqual(0);
          expect(estimateMonthlyVndForWatts(watts, 8, actualMonthKwh, DEFAULT_SETTINGS, 30)).toBeGreaterThanOrEqual(0);
        }
      ),
      { numRuns: 150 }
    );
  });

  it('Daily History Week Summary: 7 consecutive days Mon..Sun with exact sum conservation', () => {
    const todayKey = '2026-12-27';
    const mon = getMondayOfWeek(todayKey);
    expect(shiftDateKey(mon, 6)).toBe('2026-12-27');

    const week = buildCalendarWeekSummary({
      days: [],
      todayKey,
      weekOffset: 0,
      effectiveRateVndPerKwh: 2500,
      liveTodayKwh: 2.5,
      liveTodayActiveSec: 7200,
      liveWallWatts: 180,
    });
    expect(week.days).toHaveLength(7);
    expect(week.totalKwh).toBeCloseTo(week.days.reduce((a, d) => a + d.kwh, 0), 8);
    expect(week.totalCostVnd).toBeCloseTo(week.days.reduce((a, d) => a + d.costVnd, 0), 8);
    expect(classifyWorkloadBucket({ cpuUtilPct: 85, gpuUtilPct: 10, userActive: true })).toBe('game-heavy');
  });
});

describe('Cross-Engine Golden Vector Parity (TypeScript side — paired with Rust cargo test)', () => {
  it('matches every tariff golden vector exactly', () => {
    for (const v of parityVectors.tariffVectors) {
      const settings = makeSettings(
        v.mode as TariffMode,
        v.baselineKwh,
        v.vatPercent,
        v.fixedRateVnd
      );
      const bill = calculatePcElectricityCost(v.pcKwh, settings);
      const marginal = getMarginalRateVndPerKwh(v.pcKwh, settings);

      expect(bill.totalVnd, v.name).toBeCloseTo(v.expectedTotalVnd, 4);
      expect(bill.effectiveRateVndPerKwh, v.name).toBeCloseTo(v.expectedEffectiveRate, 4);
      expect(marginal, v.name).toBeCloseTo(v.expectedMarginalRate, 4);
    }
  });

  it('matches every budget inverse vector with exact round-trip reconstruction', () => {
    for (const v of parityVectors.budgetInverseVectors) {
      const settings = makeSettings(
        v.mode as TariffMode,
        v.baselineKwh,
        v.vatPercent,
        v.fixedRateVnd
      );
      const kwh = solveMonthlyKwhForVndBudget(v.targetVnd, settings);
      const bill = calculatePcElectricityCost(kwh, settings);
      expect(bill.totalVnd, v.name).toBeCloseTo(v.targetVnd, 4);
    }
  });

  it('matches every refresh-rate vector exactly', () => {
    for (const v of parityVectors.refreshHzVectors) {
      expect(
        resolveModeTargetHz(v.mode as 'freedom' | 'balanced' | 'eco' | 'ultra', v.rates)
      ).toBe(v.expected);
    }
  });

  it('matches every PSU vector within physical bounds', () => {
    for (const v of parityVectors.psuVectors) {
      const eff = computePsuEfficiencyAtLoad(v.ratedEff, v.dcWatts, v.psuRatedWatts);
      expect(eff).toBeGreaterThanOrEqual(0.72);
      expect(eff).toBeLessThanOrEqual(0.96);
    }
  });

  it('matches every savings vector with exact 0.1W conservation', () => {
    const profile = createEmptyBaselineProfile();
    for (const v of parityVectors.savingsVectors) {
      const res = evaluateTickSavings({
        actualWallWatts: v.actualWallWatts,
        cpuWatts: v.cpuWatts,
        gpuWatts: Math.max(0, v.actualWallWatts - v.cpuWatts - v.displayWatts),
        displayWatts: v.displayWatts,
        cpuUtilPct: v.cpuUtilPct,
        gpuUtilPct: v.gpuUtilPct,
        userActive: v.userActive,
        psuEfficiency: v.psuEfficiency,
        effectiveMode: v.effectiveMode as 'freedom' | 'balanced' | 'eco' | 'ultra',
        activePowerPlan: v.activePowerPlan as 'high' | 'balanced' | 'saver',
        currentRefreshHz: v.currentRefreshHz,
        maxRefreshHz: v.maxRefreshHz,
        monitorOffBySaver: v.monitorOffBySaver,
        expectedMonitorOnWatts: v.expectedMonitorOnWatts,
        mitigatedApps: v.mitigatedApps.map((m) => ({ ...m, kind: 'eco' as const })),
        profile,
      });

      expect(res.calibrationSource, v.name).toBe(v.expectedCalibrationSource);
      if (v.expectedSavedTotal !== undefined) {
        expect(res.savedWattsTotal, v.name).toBe(v.expectedSavedTotal);
      }
      const sum =
        Math.round((res.monitorOffWatts + res.appMitigationWatts + res.modeAndHzWatts) * 10) / 10;
      expect(sum, v.name).toBe(res.savedWattsTotal);
    }
  });

  it('matches every sleep power, laptop recharge, and smart plug parity vector', () => {
    for (const v of parityVectors.sleepPowerVectors) {
      const out = resolveSleepWallPower(v.state as SleepState, v.acOnline, {
        enabled: v.enabled,
        isLaptop: v.isLaptop,
        customPcSleepWatts: v.customPcSleepWatts,
        calibratedPcSleepWatts: v.calibratedPcSleepWatts,
        externalMonitorCount: v.externalMonitorCount,
        externalMonitorStandbyWatts: v.externalMonitorStandbyWatts,
      });
      expect(out.pcWatts, v.name).toBeCloseTo(v.expectedPcWatts, 6);
      expect(out.displayWatts, v.name).toBeCloseTo(v.expectedDisplayWatts, 6);
      expect(out.totalWatts, v.name).toBeCloseTo(v.expectedTotalWatts, 6);
    }

    for (const v of parityVectors.laptopSleepVectors) {
      const kwh = computeLaptopSleepWallKwh({
        acStart: v.acStart,
        acEnd: v.acEnd,
        battStartWh: v.battStartWh,
        battEndWh: v.battEndWh,
        standbyWallWatts: v.standbyWallWatts,
        dtSec: v.dtSec,
        chargerEfficiency: v.chargerEfficiency,
      });
      expect(kwh, v.name).toBeCloseTo(v.expectedKwh, 6);
    }

    for (const v of parityVectors.smartPlugSleepVectors) {
      const out = reconcileSmartPlugSleepGap({
        counterKind: v.counterKind as PlugCounterKind,
        c0Kwh: v.c0Kwh,
        c1Kwh: v.c1Kwh,
        sameLocalDay: v.sameLocalDay,
        sameLocalMonth: v.sameLocalMonth,
        month0Kwh: v.month0Kwh,
        month1Kwh: v.month1Kwh,
        dtSec: v.dtSec,
        dtPostMidnightSec: v.dtPostMidnightSec,
        otherStripWatts: v.otherStripWatts,
        modelTotalSleepWatts: v.modelTotalSleepWatts,
        extDisplayStandbyWatts: v.extDisplayStandbyWatts,
        isLaptop: v.isLaptop,
        sleepState: v.sleepState as SleepState,
        prevCalibratedPcWatts: v.prevCalibratedPcWatts,
      });
      expect(out.usedPlugCounter, v.name).toBe(v.expectedUsedPlug);
      expect(out.sleepKwh, v.name).toBeCloseTo(v.expectedSleepKwh, 6);
      expect(out.updatedCalibratedPcWatts, v.name).toBeCloseTo(v.expectedCalibratedPcWatts, 6);
    }
  });
});

describe('Sleep & Standby Energy Property Invariants (fast-check)', () => {
  it('Hour reconciliation enforces 3-state simplex, strict idempotence, and zero compute leakage', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 0.05, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 3, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0.5, max: 25, noNaN: true, noDefaultInfinity: true }),
        (liveSec, evOnSec, evSleepSec, evSleepKwh, dispW, pcW) => {
          const pass1 = reconcileHourBucketSleepAndActive(
            liveSec,
            0,
            0,
            0,
            evOnSec,
            evSleepSec,
            evSleepKwh
          );
          expect(pass1.nextSleepSec).toBeGreaterThanOrEqual(0);
          expect(pass1.nextBfSec).toBeGreaterThanOrEqual(0);
          expect(liveSec + pass1.nextBfSec + pass1.nextSleepSec).toBeLessThanOrEqual(3600 + 1e-6);

          // Strict idempotence on second pass
          const pass2 = reconcileHourBucketSleepAndActive(
            liveSec,
            pass1.nextBfSec,
            pass1.nextSleepSec,
            pass1.nextSleepKwh,
            evOnSec,
            evSleepSec,
            evSleepKwh
          );
          expect(pass2.deltaSleepSec).toBe(0);
          expect(pass2.deltaSleepKwh).toBe(0);
          expect(pass2.deltaBfSec).toBe(0);

          // Category conservation & SRUM zero-leakage
          const split = splitSleepCategoryKwh(pass1.deltaSleepKwh, dispW, dispW + pcW);
          expect(split.compute).toBe(0);
          expect(split.peripheral).toBe(0);
          expect(split.display + split.system).toBeCloseTo(pass1.deltaSleepKwh, 12);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Live encroachment trims backfill before sleep & activeAvgWatts never explodes under long sleep', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0.2, max: 5.0, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 20, max: 400, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 10, max: 3600, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 0.2, noNaN: true, noDefaultInfinity: true }),
        (rawL, rawB, rawS, dt, activeW, activeSec, sleepKwh) => {
          const total = rawL + rawB + rawS;
          const scale = total > 3600 ? 3600 / total : 1;
          const L = rawL * scale;
          const B = rawB * scale;
          const S = rawS * scale;
          const enc = computeLiveTickEncroachment(L, B, S, 0.005, dt);
          expect(enc.nextLiveSec + enc.nextBfSec + enc.nextSleepSec).toBeLessThanOrEqual(
            3600 + 1e-6
          );
          if (S <= Math.max(0, 3600 - enc.nextLiveSec)) {
            expect(enc.nextSleepSec).toBeCloseTo(S, 9);
            expect(enc.sleepEnergyTrimKwh).toBe(0);
          }

          const activeKwh = (activeW * activeSec) / 3_600_000;
          const recovered = activeAvgWatts(activeKwh + sleepKwh, sleepKwh, activeSec);
          expect(recovered).not.toBeNull();
          expect(recovered!).toBeCloseTo(activeW, 6);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Smart plug gap reconciliation always stays inside physical safety envelope [P_min, P_max]', () => {
    fc.assert(
      fc.property(
        fc.constantFrom<PlugCounterKind>('lifetime', 'daily'),
        fc.double({ min: 0, max: 1000, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 1000, noNaN: true, noDefaultInfinity: true }),
        fc.boolean(),
        fc.double({ min: 60, max: 86400, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 50, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0.5, max: 12, noNaN: true, noDefaultInfinity: true }),
        fc.boolean(),
        fc.constantFrom<SleepState>('S3', 'S0ix'),
        (kind, c0, c1, sameDay, dtSec, otherW, modelW, isLaptop, state) => {
          const [pMin, pMax] = smartPlugSleepSanityBounds(state, isLaptop, 0.5);
          const out = reconcileSmartPlugSleepGap({
            counterKind: kind,
            c0Kwh: c0,
            c1Kwh: c1,
            sameLocalDay: sameDay,
            sameLocalMonth: true,
            month0Kwh: c0,
            month1Kwh: c1,
            dtSec,
            dtPostMidnightSec: 1800,
            otherStripWatts: otherW,
            modelTotalSleepWatts: modelW,
            extDisplayStandbyWatts: 0.5,
            isLaptop,
            sleepState: state,
            prevCalibratedPcWatts: null,
          });
          expect(out.effectiveWallWatts).toBeGreaterThanOrEqual(pMin - 1e-9);
          expect(out.effectiveWallWatts).toBeLessThanOrEqual(pMax + 1e-9);
          expect(out.sleepKwh).toBeCloseTo((out.effectiveWallWatts * dtSec) / 3_600_000, 12);
        }
      ),
      { numRuns: 300 }
    );
  });
});

import {
  AUDIO_PEAK_THRESHOLD,
  VIDEO_DECODE_THRESHOLD_PCT,
  clampStageMinutes,
  computeDerivedTimeline,
  evaluateKeepAwakeUnion,
  evaluateSafetyDominance,
  isCrossMidnightSchedule,
  isScheduleActiveAt,
} from '../src/lib/idlePolicy';
import {
  ISO_WEEKDAYS,
  MINUTES_PER_DAY,
  MINUTES_PER_WEEK,
  computeWeeklyKeepAwakeMinutes,
  expandScheduleToTimetableBlocks,
  isMinuteCoveredByBlocks,
  layoutTimetableDayLanes,
  normalizeUniqueWeekdays,
  scheduleDurationMinutes,
} from '../src/lib/keepAwakeTimetable';
import type {
  AppCategoryId,
  AppLiveMetric,
  AppMediaActivitySample,
  KeepAwakeAppRule,
  KeepAwakeSchedule,
  StageProfileConfig,
} from '../src/types/telemetry';

describe('Idle Policy Cross-Engine Golden Vector Parity (TypeScript side — paired with Rust cargo test)', () => {
  it('matches every idleScheduleVectors golden vector identically', () => {
    for (const v of parityVectors.idleScheduleVectors) {
      if (v.checkSingleSchedule && v.schedules.length === 1) {
        const single = isScheduleActiveAt(v.schedules[0], v.weekdayIso, v.secOfDay);
        expect(single, `${v.name} (single)`).toBe(v.expectedSingleScheduleRemainingSec);
      }
      const res = evaluateKeepAwakeUnion(
        v.schedules,
        v.oneShotUntilMs,
        v.oneShotLabel,
        v.nowMs,
        v.weekdayIso,
        v.secOfDay
      );
      expect(res.active, v.name).toBe(v.expectedActive);
      expect(res.activeUntilMs, v.name).toBe(v.expectedActiveUntilMs);
      expect(res.remainingSec, v.name).toBe(v.expectedRemainingSec);
      expect(res.matchedScheduleNames, v.name).toEqual(v.expectedMatchedScheduleNames);
      expect(res.oneshotActive, v.name).toBe(v.expectedOneshotActive);
      expect(res.oneshotLabel, v.name).toBe(v.expectedOneshotLabel);
    }
  });

  it('matches every idleTimelineVectors golden vector identically', () => {
    for (const v of parityVectors.idleTimelineVectors) {
      const out = computeDerivedTimeline(v.profile, v.sleepToShutdownSupported);
      expect(out.monitorOffAtMin, v.name).toBe(v.expectedMonitorOffAtMin);
      expect(out.sleepAtMin, v.name).toBe(v.expectedSleepAtMin);
      expect(out.shutdownAtMin, v.name).toBe(v.expectedShutdownAtMin);
      expect(out.relativeSummaryVi, v.name).toBe(v.expectedRelativeSummaryVi);
    }
  });

  it('matches every idleSafetyDominanceVectors golden vector identically (including videoDecodeAttributed counterexamples)', () => {
    for (const v of parityVectors.idleSafetyDominanceVectors) {
      const apps: AppLiveMetric[] = v.apps.map((a) => ({
        ...a,
        category: a.category as AppCategoryId | undefined,
      }));
      const mediaActivity: AppMediaActivitySample[] = v.mediaActivity.map((m) => ({
        ...m,
        videoDecodeAttributed: m.videoDecodeAttributed,
      }));
      const out = evaluateSafetyDominance({
        profile: v.profile,
        keepAwakeWindow: v.keepAwakeWindow,
        keepAwakeApps: v.keepAwakeApps,
        mediaActivity,
        presentationModeActive: v.presentationModeActive,
        foregroundAppKey: v.foregroundAppKey,
        apps,
        gpuVideoEncodePct: v.gpuVideoEncodePct,
        protectUnsavedWork: v.protectUnsavedWork,
        blockOnAmbiguousWorkload: v.blockOnAmbiguousWorkload,
        unsavedWorkAppKeys: v.unsavedWorkAppKeys,
        ambiguousWorkloadActive: v.ambiguousWorkloadActive,
        ambiguousWorkloadLabel: v.ambiguousWorkloadLabel,
        ambiguousWorkloadKeys: v.ambiguousWorkloadKeys,
        manualMonitorOffLatched: v.manualMonitorOffLatched,
        sleepToShutdownCapability: v.sleepToShutdownCapability,
      });

      expect(out.allowMonitorOff, v.name).toBe(v.expectedAllowMonitorOff);
      expect(out.allowSleep, v.name).toBe(v.expectedAllowSleep);
      expect(out.allowShutdown, v.name).toBe(v.expectedAllowShutdown);
      expect(out.freezeBlockedAppKeys, v.name).toEqual(v.expectedFreezeBlockedAppKeys);
      expect(
        out.displayBlockers.map((b) => b.kind),
        v.name
      ).toEqual(v.expectedDisplayBlockerKinds);
      expect(
        out.systemBlockers.map((b) => b.kind),
        v.name
      ).toEqual(v.expectedSystemBlockerKinds);
    }
  });
});

describe('Idle Policy Property Invariants (fast-check)', () => {
  const fmtHhMm = (totalMin: number): string => {
    const hh = Math.floor(totalMin / 60);
    const mm = totalMin % 60;
    return `${String(hh).padStart(2, '0')}:${String(mm).padStart(2, '0')}`;
  };

  it('Cross-midnight & same-day schedules enforce disjointness, daytime gap exclusion, and remaining-time bounds [1, 86400]', () => {
    fc.assert(
      fc.property(
        fc.integer({ min: 0, max: 1439 }),
        fc.integer({ min: 0, max: 1439 }),
        fc.subarray([1, 2, 3, 4, 5, 6, 7], { minLength: 1 }),
        fc.integer({ min: 1, max: 7 }),
        fc.integer({ min: 0, max: 86399 }),
        (startMin, endMin, days, weekdayIso, secOfDay) => {
          const sched: KeepAwakeSchedule = {
            id: 'prop',
            name: 'Lịch kiểm thử',
            enabled: true,
            startTime: fmtHhMm(startMin),
            endTime: fmtHhMm(endMin),
            daysOfWeek: days,
          };

          const rem = isScheduleActiveAt(sched, weekdayIso, secOfDay);
          if (startMin === endMin) {
            expect(rem).toBeNull();
            return;
          }

          const cross = isCrossMidnightSchedule(sched.startTime, sched.endTime);
          expect(cross).toBe(startMin > endMin);

          if (cross) {
            // Daytime gap [endMin*60, startMin*60) must NEVER be active regardless of daysOfWeek
            if (secOfDay >= endMin * 60 && secOfDay < startMin * 60) {
              expect(rem).toBeNull();
            }
          } else if (secOfDay < startMin * 60 || secOfDay >= endMin * 60) {
            expect(rem).toBeNull();
          }

          if (rem !== null) {
            expect(rem).toBeGreaterThanOrEqual(1);
            expect(rem).toBeLessThanOrEqual(86400);
          }

          // Single-schedule union must agree identically with isScheduleActiveAt
          const union = evaluateKeepAwakeUnion([sched], null, null, 1_700_000_000_000, weekdayIso, secOfDay);
          expect(union.active).toBe(rem !== null);
          expect(union.remainingSec).toBe(rem ?? 0);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Union of overlapping schedules + one-shot always covers at least the longest individual active window', () => {
    const schedArb: fc.Arbitrary<KeepAwakeSchedule> = fc
      .tuple(
        fc.integer({ min: 0, max: 1439 }),
        fc.integer({ min: 0, max: 1439 }),
        fc.boolean(),
        fc.subarray([1, 2, 3, 4, 5, 6, 7], { minLength: 0 })
      )
      .map(([s, e, enabled, days]): KeepAwakeSchedule => ({
        id: 's',
        name: 'Ca',
        enabled,
        startTime: fmtHhMm(s),
        endTime: fmtHhMm(e),
        daysOfWeek: days,
      }));

    fc.assert(
      fc.property(
        fc.array(schedArb, { minLength: 1, maxLength: 5 }),
        fc.integer({ min: -600, max: 14400 }),
        fc.integer({ min: 1, max: 7 }),
        fc.integer({ min: 0, max: 86399 }),
        (schedules, oneshotDeltaSec, weekdayIso, secOfDay) => {
          const nowMs = 1_700_000_000_000;
          const oneShotUntilMs = oneshotDeltaSec > 0 ? nowMs + oneshotDeltaSec * 1000 : null;
          const namedSchedules = schedules.map((s, idx) => ({
            ...s,
            id: `s-${idx}`,
            name: `Ca ${idx}`,
          }));

          const union = evaluateKeepAwakeUnion(
            namedSchedules,
            oneShotUntilMs,
            'Giữ sáng nhanh',
            nowMs,
            weekdayIso,
            secOfDay
          );

          let maxIndividualRem = oneshotDeltaSec > 0 ? oneshotDeltaSec : 0;
          for (const s of namedSchedules) {
            const r = isScheduleActiveAt(s, weekdayIso, secOfDay);
            if (r !== null && r > maxIndividualRem) {
              maxIndividualRem = r;
            }
          }

          if (maxIndividualRem > 0) {
            expect(union.active).toBe(true);
            expect(union.remainingSec).toBeGreaterThanOrEqual(maxIndividualRem);
            expect(union.activeUntilMs).toBe(nowMs + union.remainingSec * 1000);
          } else {
            expect(union.active).toBe(false);
            expect(union.remainingSec).toBe(0);
            expect(union.activeUntilMs).toBeNull();
          }
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Derived stage-relative timeline is strictly monotonic, bounded in [1, 4320], and blocks Sleep->Shutdown when unsupported', () => {
    fc.assert(
      fc.property(
        fc.boolean(),
        fc.integer({ min: -50, max: 3000 }),
        fc.boolean(),
        fc.integer({ min: -50, max: 3000 }),
        fc.boolean(),
        fc.integer({ min: -50, max: 3000 }),
        fc.boolean(),
        (monEn, monMin, slpEn, slpMin, shdEn, shdMin, supported) => {
          const profile: StageProfileConfig = {
            monitorOffEnabled: monEn,
            monitorOffMin: monMin,
            sleepEnabled: slpEn,
            sleepAfterMin: slpMin,
            shutdownEnabled: shdEn,
            shutdownAfterMin: shdMin,
          };
          const out = computeDerivedTimeline(profile, supported);

          for (const milestone of [out.monitorOffAtMin, out.sleepAtMin, out.shutdownAtMin]) {
            if (milestone !== null) {
              expect(milestone).toBeGreaterThanOrEqual(1);
              expect(milestone).toBeLessThanOrEqual(4320);
            }
          }

          if (out.monitorOffAtMin !== null) {
            expect(out.monitorOffAtMin).toBe(clampStageMinutes(monMin));
          }
          if (out.monitorOffAtMin !== null && out.sleepAtMin !== null) {
            expect(out.sleepAtMin).toBeGreaterThan(out.monitorOffAtMin);
          }
          if (out.sleepAtMin !== null && out.shutdownAtMin !== null) {
            expect(out.shutdownAtMin).toBeGreaterThan(out.sleepAtMin);
          }
          if (out.monitorOffAtMin !== null && out.shutdownAtMin !== null) {
            expect(out.shutdownAtMin).toBeGreaterThan(out.monitorOffAtMin);
          }
          if (slpEn && shdEn && !supported) {
            expect(out.shutdownAtMin).toBeNull();
          }
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Multi-app safety dominance lattice & per-PID videoDecodeAttributed isolation hold across randomized states', () => {
    fc.assert(
      fc.property(
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.double({ min: 0, max: 0.8, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 40, noNaN: true, noDefaultInfinity: true }),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.boolean(),
        fc.constantFrom('none', 'python', 'ffmpeg'),
        (
          manualOff,
          schedActive,
          winVisible,
          audioMuted,
          gsmtcPlaying,
          videoAttributed,
          hasBlenderRender,
          audioPeak,
          videoDecodePct,
          hasVscodeUnsaved,
          protectUnsaved,
          slpAndShd,
          capSupported,
          gsmtcIsVideo,
          shellPresentation,
          blockOnAmbiguousWorkload,
          lowLoadApp
        ) => {
          const profile: StageProfileConfig = {
            monitorOffEnabled: true,
            monitorOffMin: 10,
            sleepEnabled: slpAndShd,
            sleepAfterMin: 20,
            shutdownEnabled: slpAndShd,
            shutdownAfterMin: 30,
          };
          const rule: KeepAwakeAppRule = {
            appKey: 'operagx',
            name: 'Opera GX',
            exeHint: 'opera.exe',
            enabled: true,
            allowAudio: true,
            allowVideo: true,
            allowPresentation: true,
          };
          const sample: AppMediaActivitySample = {
            appKey: 'operagx',
            name: 'Opera GX',
            audioActive: audioPeak > 0,
            audioPeak,
            audioMuted,
            gsmtcPlaying,
            gsmtcIsVideo,
            windowVisible: winVisible,
            isPresentationWindow: false,
            videoDecodePct,
            videoDecodeAttributed: videoAttributed,
          };
          // Unselected background app with high attributed decode must NEVER block monitor off
          const unrelatedVlc: AppMediaActivitySample = {
            appKey: 'vlc',
            name: 'VLC',
            audioActive: false,
            audioPeak: 0,
            audioMuted: true,
            gsmtcPlaying: true,
            gsmtcIsVideo: true,
            windowVisible: true,
            isPresentationWindow: false,
            videoDecodePct: 35,
            videoDecodeAttributed: true,
          };

          const apps: AppLiveMetric[] = [
            {
              appKey: 'valorant',
              name: 'VALORANT',
              exeName: 'VALORANT.exe',
              exePath: '',
              watts: 35,
              cpuWatts: 15,
              gpuWatts: 20,
              cpuPct: 20,
              gpuPct: 25,
              ramMb: 3000,
              isForeground: true,
              windowTitle: 'VALORANT',
              category: 'game',
            },
          ];
          if (hasBlenderRender) {
            apps.push({
              appKey: 'blender',
              name: 'Blender',
              exeName: 'blender.exe',
              exePath: '',
              watts: 90,
              cpuWatts: 40,
              gpuWatts: 50,
              cpuPct: 55,
              gpuPct: 70,
              ramMb: 6000,
              isForeground: false,
              windowTitle: 'Blender',
              category: 'creative',
            });
          }
          if (hasVscodeUnsaved) {
            apps.push({
              appKey: 'vscode',
              name: 'VS Code',
              exeName: 'Code.exe',
              exePath: '',
              watts: 2,
              cpuWatts: 1.5,
              gpuWatts: 0.5,
              cpuPct: 1,
              gpuPct: 0,
              ramMb: 900,
              isForeground: false,
              windowTitle: 'VS Code',
              category: 'dev',
            });
          }

          if (lowLoadApp !== 'none') {
            apps.push({ ...apps[0], appKey: lowLoadApp, name: lowLoadApp, category: 'dev',
              exeName: `${lowLoadApp}.exe`, isForeground: false, cpuPct: 0, gpuPct: 0, watts: 0, ramMb: 30 });
          }
          const out = evaluateSafetyDominance({
            profile,
            keepAwakeWindow: {
              active: schedActive,
              activeUntilMs: schedActive ? 1_700_003_600_000 : null,
              remainingSec: schedActive ? 3600 : 0,
              matchedScheduleNames: schedActive ? ['Học tối'] : [],
              oneshotActive: false,
              oneshotLabel: null,
            },
            keepAwakeApps: [rule],
            mediaActivity: [sample, unrelatedVlc],
            presentationModeActive: shellPresentation,
            foregroundAppKey: 'operagx',
            apps,
            gpuVideoEncodePct: 0,
            protectUnsavedWork: protectUnsaved,
            blockOnAmbiguousWorkload,
            manualMonitorOffLatched: manualOff,
            sleepToShutdownCapability: {
              supported: capSupported,
              code: capSupported ? 'supported_s3_rtc' : 'unsupported_no_wake_scheduler',
              reasonVi: 'Test',
            },
          });

          const expectedAudioBlock = !audioMuted && audioPeak > AUDIO_PEAK_THRESHOLD;
          const expectedVideoBlock =
            winVisible &&
            ((gsmtcPlaying && gsmtcIsVideo) || (videoAttributed && videoDecodePct >= VIDEO_DECODE_THRESHOLD_PCT));
          const expectedDisplayBlock = schedActive || expectedAudioBlock || expectedVideoBlock;
          const expectedWorkloadBlock = hasBlenderRender || lowLoadApp === 'ffmpeg' ||
            (lowLoadApp === 'python' && blockOnAmbiguousWorkload);

          expect(out.allowMonitorOff).toBe(manualOff || !expectedDisplayBlock);
          expect(out.allowSleep).toBe(!expectedWorkloadBlock);

          const unsavedEffective = protectUnsaved && (hasBlenderRender || hasVscodeUnsaved);
          const capBlock = slpAndShd && !capSupported;
          expect(out.allowShutdown).toBe(!expectedWorkloadBlock && !unsavedEffective && !capBlock);
          if (lowLoadApp !== 'none') expect(out.freezeBlockedAppKeys).toContain(lowLoadApp);

          if (hasBlenderRender) {
            expect(out.freezeBlockedAppKeys).toContain('blender');
          }
        }
      ),
      { numRuns: 300 }
    );
  });

  it('PROP: computeAppWallReconciliation strictly conserves wall kWh and VND cost across all non-negative inputs', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0, max: 200, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 50, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 50, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 6000, noNaN: true, noDefaultInfinity: true }),
        (wallKwh, visibleAppsKwh, hiddenBackgroundKwh, rate) => {
          const rec = computeAppWallReconciliation({
            wallKwh,
            visibleAppsKwh,
            hiddenBackgroundKwh,
            effectiveRateVndPerKwh: rate,
          });
          expect(rec.overheadKwh).toBeGreaterThanOrEqual(0);
          expect(rec.overheadCostVnd).toBeGreaterThanOrEqual(0);
          expect(rec.visibleAppsKwh + rec.hiddenBackgroundKwh + rec.overheadKwh).toBeCloseTo(
            rec.wallKwh,
            9
          );
          expect(
            rec.visibleAppsCostVnd + rec.hiddenBackgroundCostVnd + rec.overheadCostVnd
          ).toBeCloseTo(rec.wallCostVnd, 6);
          expect(rec.appsSharePct).toBeGreaterThanOrEqual(0);
          expect(rec.appsSharePct).toBeLessThanOrEqual(100);
        }
      ),
      { numRuns: 300 }
    );
  });

  it('PROP: resolveTodayBudgetCardState keeps today electricity color safe below 80% and avoids "Đã vượt" below 100%', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0, max: 250, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 250, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 250, noNaN: true, noDefaultInfinity: true }),
        fc.boolean(),
        (todayPct, todayTimePct, monthPct, dailyTimeCapEnabled) => {
          const card = resolveTodayBudgetCardState(
            {
              enabled: true,
              monthlyGoalVnd: 150000,
              monthlyGoalKwh: 60,
              monthSpentVnd: (monthPct / 100) * 150000,
              monthSpentKwh: (monthPct / 100) * 60,
              monthPct,
              dailyCapVnd: 10000,
              dailyCapKwh: 4,
              todaySpentVnd: (todayPct / 100) * 10000,
              todaySpentKwh: (todayPct / 100) * 4,
              todayPct,
              todayActiveSec: (todayTimePct / 100) * 8 * 3600,
              dailyTimeCapSec: 8 * 3600,
              todayTimePct: dailyTimeCapEnabled ? todayTimePct : 0,
              status:
                Math.max(todayPct, monthPct, dailyTimeCapEnabled ? todayTimePct : 0) >= 100
                  ? 'exceeded'
                  : Math.max(todayPct, monthPct, dailyTimeCapEnabled ? todayTimePct : 0) >= 80
                    ? 'warning'
                    : 'safe',
              nextTierLabel: null,
              kwhToNextTier: null,
              nextTierRateVnd: null,
            },
            dailyTimeCapEnabled
          );

          if (todayPct < 80) {
            expect(card.energyStatus).toBe('safe');
          } else if (todayPct < 100) {
            expect(card.energyStatus).toBe('warning');
          } else {
            expect(card.energyStatus).toBe('exceeded');
          }

          if (todayPct < 100) {
            expect(card.badgeLabel).not.toBe('Đã vượt');
          } else {
            expect(card.badgeLabel).toBe('Đã vượt');
          }

          if (todayPct < 80 && dailyTimeCapEnabled && todayTimePct >= 100) {
            expect(card.badgeLabel).toBe('Vượt giờ dùng');
            expect(card.badgeTone).toBe('danger');
            expect(card.secondaryNote).toContain('Giờ bật máy:');
          }
        }
      ),
      { numRuns: 300 }
    );
  });

  it('Largest-remainder integer allocation strictly conserves target sum and obeys quota rule', () => {
    fc.assert(
      fc.property(
        fc.array(fc.double({ min: 0, max: 50000, noNaN: true, noDefaultInfinity: true }), {
          minLength: 1,
          maxLength: 12,
        }),
        (values) => {
          const rawTotal = values.reduce((a, b) => a + b, 0);
          const expectedSum = Math.round(rawTotal);
          const alloc = allocateLargestRemainder(values);
          expect(alloc).toHaveLength(values.length);
          expect(alloc.reduce((a, b) => a + b, 0)).toBe(expectedSum);
          if (rawTotal > 0) {
            const scale = expectedSum / rawTotal;
            for (let i = 0; i < values.length; i++) {
              expect(alloc[i]).toBeGreaterThanOrEqual(0);
              expect(Number.isInteger(alloc[i])).toBe(true);
              expect(Math.abs(alloc[i] - values[i] * scale)).toBeLessThan(1 + 1e-9);
            }
          }
        }
      ),
      { numRuns: 250 }
    );
  });

  it('4-way app-to-compute-to-wall reconciliation strictly conserves kWh and VND', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0, max: 20, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 20, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 10, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 5, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 1500, max: 4500, noNaN: true, noDefaultInfinity: true }),
        (wallKwh, computeKwh, visibleAppsKwh, hiddenBackgroundKwh, rate) => {
          const r = computeAppWallReconciliation({
            wallKwh,
            computeKwh,
            visibleAppsKwh,
            hiddenBackgroundKwh,
            effectiveRateVndPerKwh: rate,
          });
          expect(r.unattributedComputeKwh).toBeGreaterThanOrEqual(0);
          expect(r.hardwareOverheadKwh).toBeGreaterThanOrEqual(0);
          expect(
            r.visibleAppsKwh +
              r.hiddenBackgroundKwh +
              r.unattributedComputeKwh +
              r.hardwareOverheadKwh
          ).toBeCloseTo(r.wallKwh, 8);
          expect(
            r.visibleAppsCostVnd +
              r.hiddenBackgroundCostVnd +
              r.unattributedComputeCostVnd +
              r.hardwareOverheadCostVnd
          ).toBeCloseTo(r.wallCostVnd, 6);
        }
      ),
      { numRuns: 250 }
    );
  });

  it('Hardware period breakdown conserves 4 categories, compute split, and system sub-items across arbitrary loads', () => {
    fc.assert(
      fc.property(
        fc.double({ min: 0.01, max: 5, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0.01, max: 5, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 1, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0.01, max: 5, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 6, noNaN: true, noDefaultInfinity: true }),
        fc.double({ min: 0, max: 0.5, noNaN: true, noDefaultInfinity: true }),
        (compute, display, peripheral, system, appsKwh, sleepKwh) => {
          const totalKwh = compute + display + peripheral + system;
          const now = new Date(2026, 11, 28, 18, 0);
          const day = {
            date: '2026-12-28',
            kwh: totalKwh,
            activeSec: 36000,
            totalTrackedSec: 36000,
            sleepSec: sleepKwh > 0 ? 7200 : 0,
            sleepKwh: Math.min(sleepKwh, system + display),
            samples: 1000,
            sumWatts: 100000,
            peakWatts: 200,
            categoryKwh: { compute, display, peripheral, system },
            hours: [],
            apps: {
              sample: {
                appKey: 'sample',
                name: 'Sample',
                exeName: 'sample.exe',
                kwh: appsKwh,
                foregroundSec: 3600,
                backgroundSec: 0,
                peakWatts: 100,
                sumWatts: 0,
                samples: 0,
                cpuKwh: appsKwh * 0.5,
                gpuKwh: appsKwh * 0.5,
              },
            },
          };
          const res = computeHardwarePeriodBreakdown({
            history: { days: [day], recentMinutes: [], appIcons: {} },
            snapshot: null,
            settings: DEFAULT_SETTINGS,
            scope: 'today',
            now,
          });
          expect(res.rows.reduce((s, r) => s + r.kwh, 0)).toBeCloseTo(res.totalKwh, 6);
          expect(res.appsDynamicKwh + res.computeStaticIdleKwh).toBeCloseTo(res.computeTotalKwh, 6);
          if (res.totalCostVnd >= 10) {
            expect(res.rows.reduce((s, r) => s + r.displayCostVnd, 0)).toBe(
              Math.round(res.totalCostVnd)
            );
          }
          expect(res.rows.reduce((s, r) => s + r.displaySharePct, 0)).toBe(100);
        }
      ),
      { numRuns: 200 }
    );
  });

  it('Keep-Awake TKB projection conserves total duration, matches isScheduleActiveAt, and assigns conflict-free lanes', () => {
    const fmtHhMm = (m: number) =>
      `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;

    fc.assert(
      fc.property(
        fc.integer({ min: 0, max: 1439 }),
        fc.integer({ min: 0, max: 1439 }),
        fc.subarray([1, 2, 3, 4, 5, 6, 7], { minLength: 1 }),
        fc.integer({ min: 1, max: 7 }),
        fc.integer({ min: 0, max: 1439 }),
        (startMin, endMin, days, queryDay, queryMin) => {
          const sched: KeepAwakeSchedule = {
            id: 'tkb-prop',
            name: 'Lịch TKB',
            enabled: true,
            startTime: fmtHhMm(startMin),
            endTime: fmtHhMm(endMin),
            daysOfWeek: days,
          };
          const blocks = expandScheduleToTimetableBlocks(sched, 0);
          const uniqueDays = normalizeUniqueWeekdays(days);
          const expectedPerDay = scheduleDurationMinutes(startMin, endMin);
          const sumDur = blocks.reduce((acc, b) => acc + b.durationMin, 0);
          expect(sumDur).toBe(uniqueDays.length * expectedPerDay);

          const engineActive = isScheduleActiveAt(sched, queryDay, queryMin * 60) !== null;
          const tkbCovered = isMinuteCoveredByBlocks(
            blocks,
            queryDay as (typeof ISO_WEEKDAYS)[number],
            queryMin
          );
          expect(tkbCovered).toBe(engineActive);

          const weekly = computeWeeklyKeepAwakeMinutes([sched]);
          expect(weekly.totalUniqueMinutes).toBeGreaterThanOrEqual(0);
          expect(weekly.totalUniqueMinutes).toBeLessThanOrEqual(MINUTES_PER_WEEK);
          for (const d of ISO_WEEKDAYS) {
            expect(weekly.byDayMinutes[d]).toBeGreaterThanOrEqual(0);
            expect(weekly.byDayMinutes[d]).toBeLessThanOrEqual(MINUTES_PER_DAY);
            const dayLaid = layoutTimetableDayLanes(blocks.filter((b) => b.dayIso === d));
            for (let i = 0; i < dayLaid.length; i++) {
              expect(dayLaid[i].lane).toBeGreaterThanOrEqual(0);
              expect(dayLaid[i].lane).toBeLessThan(dayLaid[i].laneCount);
              for (let j = i + 1; j < dayLaid.length; j++) {
                if (dayLaid[i].lane === dayLaid[j].lane) {
                  const disjoint =
                    dayLaid[i].endMin <= dayLaid[j].startMin ||
                    dayLaid[j].endMin <= dayLaid[i].startMin;
                  expect(disjoint).toBe(true);
                }
              }
            }
          }
        }
      ),
      { numRuns: 250 }
    );
  });
});
