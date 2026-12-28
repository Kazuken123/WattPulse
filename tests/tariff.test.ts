import { describe, expect, it } from 'vitest';
import {
  DEFAULT_SETTINGS,
  EVN_5_TIER_2026,
  EVN_6_TIER_LEGACY,
  calculatePcElectricityCost,
  calculateProgressiveBill,
  computeForecast,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
} from '../src/lib/tariff';
import { DEFAULT_ENTERPRISE_SETTINGS } from '../src/types/enterprise';

describe('Vietnam EVN electricity tariff calculations', () => {
  it('computes EVN 5-tier (QD 2892/QD-BCT) bill with 8% VAT accurately across multiple tiers', () => {
    // 250 kWh = 100*1901 + 100*2289 + 50*2894 = 190100 + 228900 + 144700 = 563700 pre-VAT
    // With 8% VAT = 563700 * 1.08 = 608796 VND
    const bill = calculateProgressiveBill(250, EVN_5_TIER_2026, 8);
    expect(bill.preVatVnd).toBeCloseTo(563700, 2);
    expect(bill.totalVnd).toBeCloseTo(608796, 2);
    expect(bill.breakdown).toHaveLength(3);
  });

  it('computes EVN 6-tier legacy bill accurately', () => {
    // 120 kWh = 50*1984 + 50*2050 + 20*2380 = 99200 + 102500 + 47600 = 249300 pre-VAT
    // With 10% VAT = 274230 VND
    const bill = calculateProgressiveBill(120, EVN_6_TIER_LEGACY, 10);
    expect(bill.preVatVnd).toBeCloseTo(249300, 2);
    expect(bill.totalVnd).toBeCloseTo(274230, 2);
  });

  it('computes marginal incremental PC bill above household baseline accurately', () => {
    // Household baseline 150 kWh + PC 100 kWh -> spans [150..200] in Tier 2 (2289) and [200..250] in Tier 3 (2894)
    // Pre-VAT = 50*2289 + 50*2894 = 114450 + 144700 = 259150; with 8% VAT = 279882 VND
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
    };
    const bill = calculatePcElectricityCost(100, settings);
    expect(bill.preVatVnd).toBeCloseTo(259150, 2);
    expect(bill.totalVnd).toBeCloseTo(279882, 2);
    expect(bill.breakdown).toHaveLength(2);
  });

  it('computes fixed room-rental rate accurately with zero extra VAT', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'fixed' as const,
      fixedRateVnd: 3800,
    };
    const bill = calculatePcElectricityCost(45.5, settings);
    expect(bill.totalVnd).toBeCloseTo(45.5 * 3800, 2);
    expect(bill.effectiveRateVndPerKwh).toBe(3800);
    expect(getMarginalRateVndPerKwh(10, settings)).toBe(3800);
  });

  it('forecasts monthly and yearly electricity cost using exact calendar month days (28/29/30/31)', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'fixed' as const,
      fixedRateVnd: 3500,
    };
    const common = {
      completedDays: [
        { kwh: 1.5, activeSec: 28800, sumWatts: 187.5 * 1000, samples: 1000 },
        { kwh: 1.7, activeSec: 32400, sumWatts: 188.9 * 1000, samples: 1000 },
      ],
      todayKwh: 0.4,
      todayActiveSec: 7200,
      todayAvgWatts: 185,
      liveWallWatts: 190,
      settings,
    };

    // December 2026 -> 31 days, 365-day year (without actualMonthKwh passed, steady-state uses full month)
    const dec = computeForecast({ ...common, now: new Date(2026, 11, 25, 12, 0) });
    expect(dec.isExtrapolatedFromShortSample).toBe(false);
    expect(dec.daysInMonth).toBe(31);
    expect(dec.daysInYear).toBe(365);
    expect(dec.avgDailyKwh).toBeCloseTo(1.6, 3);
    expect(dec.steadyStateMonthlyKwh).toBeCloseTo(1.6 * 31, 2);
    expect(dec.steadyStateMonthlyBill.totalVnd).toBeCloseTo(1.6 * 31 * 3500, 1);
    expect(dec.projectedYearlyKwh).toBeCloseTo(1.6 * 365, 2);

    // April 2027 -> 30 days
    const apr = computeForecast({ ...common, now: new Date(2027, 3, 15, 12, 0) });
    expect(apr.daysInMonth).toBe(30);
    expect(apr.steadyStateMonthlyKwh).toBeCloseTo(1.6 * 30, 2);

    // February 2027 (non-leap) -> 28 days
    const feb2027 = computeForecast({ ...common, now: new Date(2027, 1, 10, 12, 0) });
    expect(feb2027.daysInMonth).toBe(28);
    expect(feb2027.daysInYear).toBe(365);
    expect(feb2027.steadyStateMonthlyKwh).toBeCloseTo(1.6 * 28, 2);

    // February 2028 (leap year) -> 29 days, 366-day year
    const feb2028 = computeForecast({ ...common, now: new Date(2028, 1, 10, 12, 0) });
    expect(feb2028.daysInMonth).toBe(29);
    expect(feb2028.daysInYear).toBe(366);
    expect(feb2028.steadyStateMonthlyKwh).toBeCloseTo(1.6 * 29, 2);
    expect(feb2028.projectedYearlyKwh).toBeCloseTo(1.6 * 366, 2);
  });

  it('projects remaining end-of-month cost from actual month-to-date + remaining days instead of double-counting untracked early days', () => {
    // Reproduces Dec 25, 2026 20:08 with data starting Dec 15 (10 completed days averaging 1.977 kWh/day, today 1.468 kWh)
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-5-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
      billingStartDay: 1,
    };
    const decDays = [
      { date: '2026-12-15', kwh: 2.128, activeSec: 12.91 * 3600, sumWatts: 165 * 1000, samples: 1000 },
      { date: '2026-12-16', kwh: 3.844, activeSec: 23.96 * 3600, sumWatts: 160 * 1000, samples: 1000 },
      { date: '2026-12-17', kwh: 3.272, activeSec: 20.37 * 3600, sumWatts: 161 * 1000, samples: 1000 },
      { date: '2026-12-18', kwh: 1.591, activeSec: 9.81 * 3600, sumWatts: 162 * 1000, samples: 1000 },
      { date: '2026-12-19', kwh: 1.987, activeSec: 12.05 * 3600, sumWatts: 165 * 1000, samples: 1000 },
      { date: '2026-12-20', kwh: 2.035, activeSec: 12.53 * 3600, sumWatts: 162 * 1000, samples: 1000 },
      { date: '2026-12-21', kwh: 1.265, activeSec: 7.69 * 3600, sumWatts: 164 * 1000, samples: 1000 },
      { date: '2026-12-22', kwh: 1.491, activeSec: 9.08 * 3600, sumWatts: 164 * 1000, samples: 1000 },
      { date: '2026-12-23', kwh: 0.769, activeSec: 4.72 * 3600, sumWatts: 163 * 1000, samples: 1000 },
      { date: '2026-12-24', kwh: 1.385, activeSec: 8.59 * 3600, sumWatts: 161 * 1000, samples: 1000 },
    ];
    const actualMonthKwh = decDays.reduce((a, d) => a + d.kwh, 0) + 1.468; // 21.235 kWh (~52,495 VND)
    const cycle = getCurrentBillingCycle(new Date(2026, 11, 25, 20, 8), 1);

    const res = computeForecast({
      completedDays: decDays,
      todayKwh: 1.468,
      todayActiveSec: 9.22 * 3600,
      todayAvgWatts: 159,
      liveWallWatts: 150,
      settings,
      now: new Date(2026, 11, 25, 20, 8),
      daysInCycle: cycle.daysInCycle,
      billingCycle: cycle,
      actualMonthKwh,
      earliestTrackedDateKey: '2026-12-15',
    });

    expect(res.untrackedDaysBeforeStart).toBe(14);
    expect(res.trackedStartDateKey).toBe('2026-12-15');
    expect(res.daysRemaining).toBe(6);
    expect(res.avgDailyKwh).toBeCloseTo(1.9767, 3);
    // Actual (21.235) + rest of Dec 25 (1.9767 - 1.468 = 0.5087) + 6 full days (11.8602) = 33.6039 kWh
    expect(res.projectedMonthlyKwh).toBeCloseTo(33.604, 2);
    // ~83,073 VND, NOT ~158,862 VND!
    expect(res.projectedMonthlyBill.totalVnd).toBeGreaterThan(80000);
    expect(res.projectedMonthlyBill.totalVnd).toBeLessThan(86000);
    expect(res.projectedRemainingCostVnd).toBeGreaterThan(28000);
    expect(res.projectedRemainingCostVnd).toBeLessThan(33000);
    // Full-month 31-day steady-state run-rate is still computed separately (~158.9k)
    expect(res.steadyStateMonthlyKwh).toBeCloseTo(1.9767 * 31, 2);
    expect(res.steadyStateMonthlyBill.totalVnd).toBeGreaterThan(155000);
  });

  it('counts PC-off days in daily average once full-month tracking is active and caps late-night remaining kWh', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'fixed' as const,
      fixedRateVnd: 3000,
      billingStartDay: 1,
    };
    // Installed since Dec 2026 -> Jan 2027 is fully tracked from Jan 1.
    // Suppose on Jan 11 at 23:30, PC was only turned on 5 of the first 10 days (2 kWh each = 10 kWh total).
    const janDays = [
      { date: '2027-01-01', kwh: 2, activeSec: 36000, sumWatts: 200 * 100, samples: 100 },
      { date: '2027-01-03', kwh: 2, activeSec: 36000, sumWatts: 200 * 100, samples: 100 },
      { date: '2027-01-05', kwh: 2, activeSec: 36000, sumWatts: 200 * 100, samples: 100 },
      { date: '2027-01-07', kwh: 2, activeSec: 36000, sumWatts: 200 * 100, samples: 100 },
      { date: '2027-01-09', kwh: 2, activeSec: 36000, sumWatts: 200 * 100, samples: 100 },
    ];
    const now = new Date(2027, 0, 11, 23, 30); // 0.5 hours left today
    const cycle = getCurrentBillingCycle(now, 1);

    const res = computeForecast({
      completedDays: janDays,
      todayKwh: 0.1,
      todayActiveSec: 1800,
      todayAvgWatts: 200,
      liveWallWatts: 200,
      settings,
      now,
      daysInCycle: cycle.daysInCycle,
      billingCycle: cycle,
      actualMonthKwh: 10.1,
      earliestTrackedDateKey: '2026-12-15',
    });

    expect(res.untrackedDaysBeforeStart).toBe(0);
    // 10 kWh over 10 elapsed completed calendar days (Jan 1..10) = 1.0 kWh/day (not 2.0!)
    expect(res.avgDailyKwh).toBeCloseTo(1.0, 3);
    // Remaining today at 23:30 (0.5h @ 200W) is physically capped to 0.1 kWh (not 0.9 kWh!)
    // Total projected = 10.1 + 0.1 + 20 * 1.0 = 30.2 kWh
    expect(res.projectedMonthlyKwh).toBeCloseTo(30.2, 2);
  });

  it('computes monthly billing cycle starting day 1 across 31, 30, 28, and leap 29-day months', () => {
    const dec25 = getCurrentBillingCycle(new Date(2026, 11, 25), 1);
    expect(dec25.startDateKey).toBe('2026-12-01');
    expect(dec25.endDateKey).toBe('2026-12-31');
    expect(dec25.nextResetDateKey).toBe('2027-01-01');
    expect(dec25.daysInCycle).toBe(31);
    expect(dec25.daysElapsed).toBe(25);
    expect(dec25.dateKeys).toHaveLength(31);

    const feb2027 = getCurrentBillingCycle(new Date(2027, 1, 18), 1);
    expect(feb2027.startDateKey).toBe('2027-02-01');
    expect(feb2027.endDateKey).toBe('2027-02-28');
    expect(feb2027.nextResetDateKey).toBe('2027-03-01');
    expect(feb2027.daysInCycle).toBe(28);
    expect(feb2027.dateKeys).toHaveLength(28);

    const feb2028 = getCurrentBillingCycle(new Date(2028, 1, 29), 1);
    expect(feb2028.startDateKey).toBe('2028-02-01');
    expect(feb2028.endDateKey).toBe('2028-02-29');
    expect(feb2028.nextResetDateKey).toBe('2028-03-01');
    expect(feb2028.daysInCycle).toBe(29);
    expect(feb2028.dateKeys).toHaveLength(29);

    const apr2027 = getCurrentBillingCycle(new Date(2027, 3, 20), 1);
    expect(apr2027.startDateKey).toBe('2027-04-01');
    expect(apr2027.endDateKey).toBe('2027-04-30');
    expect(apr2027.nextResetDateKey).toBe('2027-05-01');
    expect(apr2027.daysInCycle).toBe(30);
    expect(apr2027.dateKeys).toHaveLength(30);

    // Custom start day (e.g., day 15) on Dec 10 should belong to Nov 15 -> Dec 14 (30 days)
    const customCycle = getCurrentBillingCycle(new Date(2026, 11, 10), 15);
    expect(customCycle.startDateKey).toBe('2026-11-15');
    expect(customCycle.endDateKey).toBe('2026-12-14');
    expect(customCycle.daysInCycle).toBe(30);
  });

  it('applies VAT to fixed tariff only in enterprise_employee mode to match Enterprise server', () => {
    const personal = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'fixed' as const,
      fixedRateVnd: 4000,
      vatPercent: 10,
    };
    expect(calculatePcElectricityCost(20, personal).totalVnd).toBeCloseTo(80000, 2);

    const employee = {
      ...personal,
      enterprise: {
        ...DEFAULT_ENTERPRISE_SETTINGS,
        appMode: 'enterprise_employee' as const,
      },
    };
    expect(calculatePcElectricityCost(20, employee).totalVnd).toBeCloseTo(88000, 2);
    expect(getMarginalRateVndPerKwh(20, employee)).toBeCloseTo(4400, 2);
  });
});
