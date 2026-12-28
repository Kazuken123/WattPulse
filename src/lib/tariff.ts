import type { AppSettings, TariffMode, TariffTier } from '../types/telemetry';
import { DEFAULT_ENTERPRISE_SETTINGS } from '../types/enterprise';
import {
  DEFAULT_BUDGET_SETTINGS,
  DEFAULT_POWER_AUTOMATION,
  DEFAULT_SMART_PLUG_SETTINGS,
} from './powerModes';
import { activeKwhOf, DEFAULT_SLEEP_TRACKING_SETTINGS } from './sleepEnergy';

/**
 * Biểu giá bán lẻ điện sinh hoạt 5 bậc mới nhất theo Quyết định 2892/QĐ-BCT
 * (áp dụng từ 01/11/2026), chưa bao gồm VAT.
 */
export const EVN_5_TIER_2026: TariffTier[] = [
  { label: 'Bậc 1 (0 – 100 kWh)', upToKwh: 100, priceVnd: 1901 },
  { label: 'Bậc 2 (101 – 200 kWh)', upToKwh: 200, priceVnd: 2289 },
  { label: 'Bậc 3 (201 – 400 kWh)', upToKwh: 400, priceVnd: 2894 },
  { label: 'Bậc 4 (401 – 700 kWh)', upToKwh: 700, priceVnd: 3456 },
  { label: 'Bậc 5 (701 kWh trở lên)', upToKwh: null, priceVnd: 3844 },
];

/**
 * Biểu giá điện sinh hoạt 6 bậc (Quyết định 1279/QĐ-BCT, 2025–10/2026), chưa VAT.
 */
export const EVN_6_TIER_LEGACY: TariffTier[] = [
  { label: 'Bậc 1 (0 – 50 kWh)', upToKwh: 50, priceVnd: 1984 },
  { label: 'Bậc 2 (51 – 100 kWh)', upToKwh: 100, priceVnd: 2050 },
  { label: 'Bậc 3 (101 – 200 kWh)', upToKwh: 200, priceVnd: 2380 },
  { label: 'Bậc 4 (201 – 300 kWh)', upToKwh: 300, priceVnd: 2998 },
  { label: 'Bậc 5 (301 – 400 kWh)', upToKwh: 400, priceVnd: 3350 },
  { label: 'Bậc 6 (401 kWh trở lên)', upToKwh: null, priceVnd: 3460 },
];

export const DEFAULT_SETTINGS: AppSettings = {
  tariffMode: 'evn-5-tier',
  fixedRateVnd: 3500,
  vatPercent: 8,
  householdBaselineKwh: 150,
  billingStartDay: 1,
  assumedDailyHoursForForecast: 8,
  psuEfficiency: 0.9,
  psuRatedWatts: 650,
  smartPlug: DEFAULT_SMART_PLUG_SETTINGS,
  sleepTracking: DEFAULT_SLEEP_TRACKING_SETTINGS,
  theme: 'dark',
  hudVisible: true,
  hudExpanded: false,
  hudClickThrough: true,
  hudOpacity: 0.96,
  hudIdleOpacity: 0.35,
  hudWidth: 412,
  hudPosition: null,
  launchAtStartup: true,
  powerAutomation: DEFAULT_POWER_AUTOMATION,
  budget: DEFAULT_BUDGET_SETTINGS,
  componentOverrides: {},
  customAccessories: [],
  customAppCategories: {},
  enterprise: DEFAULT_ENTERPRISE_SETTINGS,
};

export function getDaysInMonth(year: number, monthIndex0: number): number {
  return new Date(year, monthIndex0 + 1, 0).getDate();
}

export function isLeapYear(year: number): boolean {
  return (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
}

export interface BillingCycleRange {
  startDateKey: string; // YYYY-MM-DD (inclusive)
  endDateKey: string; // YYYY-MM-DD (inclusive, last day of cycle)
  nextResetDateKey: string; // YYYY-MM-DD
  shortLabel: string; // e.g. "Tháng 12"
  rangeLabel: string; // e.g. "từ 01/12"
  fullLabel: string; // e.g. "Tháng 12/2026 (từ 01/12)"
  daysInCycle: number;
  daysElapsed: number;
  daysRemaining: number;
  dateKeys: string[]; // every YYYY-MM-DD in this billing cycle
}

function toDateKey(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

/**
 * Xác định chu kỳ tính tiền điện hiện tại (mặc định ngày 1 mỗi tháng).
 * Nếu billingStartDay = 1: từ ngày 01 đến ngày cuối cùng của tháng hiện tại,
 * tự động reset về 0 vào ngày 01 tháng tiếp theo.
 */
export function getCurrentBillingCycle(now: Date = new Date(), billingStartDay = 1): BillingCycleRange {
  const startDay = Math.max(1, Math.min(28, Math.floor(billingStartDay || 1)));
  const y = now.getFullYear();
  const m = now.getMonth(); // 0..11
  const todayDay = now.getDate();

  let startDate: Date;
  let nextReset: Date;

  if (todayDay >= startDay) {
    startDate = new Date(y, m, startDay);
    nextReset = new Date(y, m + 1, startDay);
  } else {
    startDate = new Date(y, m - 1, startDay);
    nextReset = new Date(y, m, startDay);
  }

  const endDate = new Date(nextReset.getFullYear(), nextReset.getMonth(), nextReset.getDate() - 1);
  const dateKeys: string[] = [];
  const cursor = new Date(startDate);
  while (cursor <= endDate) {
    dateKeys.push(toDateKey(cursor));
    cursor.setDate(cursor.getDate() + 1);
  }

  const daysElapsed = Math.max(
    1,
    Math.min(dateKeys.length, daysBetweenDateKeys(toDateKey(startDate), toDateKey(now)) + 1)
  );
  const daysRemaining = Math.max(0, dateKeys.length - daysElapsed);

  const sm = startDate.getMonth() + 1;
  const sd = String(startDate.getDate()).padStart(2, '0');
  const smPad = String(sm).padStart(2, '0');
  const sy = startDate.getFullYear();

  return {
    startDateKey: toDateKey(startDate),
    endDateKey: toDateKey(endDate),
    nextResetDateKey: toDateKey(nextReset),
    shortLabel: `Tháng ${sm}`,
    rangeLabel: `từ ${sd}/${smPad}`,
    fullLabel: `Tháng ${sm}/${sy} (từ ${sd}/${smPad})`,
    daysInCycle: dateKeys.length,
    daysElapsed,
    daysRemaining,
    dateKeys,
  };
}

export function getTiersForMode(mode: TariffMode): TariffTier[] {
  if (mode === 'evn-6-tier') return EVN_6_TIER_LEGACY;
  return EVN_5_TIER_2026;
}

export interface TierBreakdownItem {
  label: string;
  kwh: number;
  unitPricePreVat: number;
  unitPriceWithVat: number;
  costVnd: number;
}

export interface BillCalculation {
  kwh: number;
  preVatVnd: number;
  vatVnd: number;
  totalVnd: number;
  effectiveRateVndPerKwh: number;
  breakdown: TierBreakdownItem[];
}

/**
 * Tính hóa đơn tiền điện lũy tiến từ 0 đến totalKwh (có tính VAT).
 */
export function calculateProgressiveBill(
  totalKwh: number,
  tiers: TariffTier[],
  vatPercent: number
): BillCalculation {
  const safeKwh = Math.max(0, totalKwh);
  const vatMult = 1 + Math.max(0, vatPercent) / 100;
  let prevBound = 0;
  let preVatVnd = 0;
  const breakdown: TierBreakdownItem[] = [];

  for (const tier of tiers) {
    if (safeKwh <= prevBound) break;
    const upper = tier.upToKwh ?? Infinity;
    const slice = Math.max(0, Math.min(safeKwh, upper) - prevBound);
    if (slice > 0) {
      const slicePreVat = slice * tier.priceVnd;
      preVatVnd += slicePreVat;
      breakdown.push({
        label: tier.label,
        kwh: slice,
        unitPricePreVat: tier.priceVnd,
        unitPriceWithVat: tier.priceVnd * vatMult,
        costVnd: slicePreVat * vatMult,
      });
    }
    prevBound = upper;
  }

  const totalVnd = preVatVnd * vatMult;
  const vatVnd = totalVnd - preVatVnd;
  const effectiveRateVndPerKwh = safeKwh > 0 ? totalVnd / safeKwh : (tiers[0]?.priceVnd ?? 0) * vatMult;

  return {
    kwh: safeKwh,
    preVatVnd,
    vatVnd,
    totalVnd,
    effectiveRateVndPerKwh,
    breakdown,
  };
}

/**
 * Tính chi phí phát sinh thực tế của riêng PC dựa trên cấu hình biểu giá:
 * - Nếu là giá cố định (phòng trọ): kwh * fixedRateVnd (đã bao gồm thuế hoặc giá chủ trọ thu).
 * - Nếu là EVN bậc thang: lấy hiệu hóa đơn giữa (baseline + pcKwh) và (baseline),
 *   phản ánh chính xác phần tiền điện tăng thêm trên hóa đơn hàng tháng của gia đình.
 */
export function calculatePcElectricityCost(pcKwh: number, settings: AppSettings): BillCalculation {
  const safeKwh = Math.max(0, pcKwh);

  if (settings.tariffMode === 'fixed') {
    const baseRate = Math.max(0, settings.fixedRateVnd);
    const applyVat = settings.enterprise?.appMode === 'enterprise_employee';
    const vatMult = applyVat ? 1 + Math.max(0, settings.vatPercent) / 100 : 1;
    const rate = baseRate * vatMult;
    const preVat = safeKwh * baseRate;
    const total = safeKwh * rate;
    return {
      kwh: safeKwh,
      preVatVnd: preVat,
      vatVnd: total - preVat,
      totalVnd: total,
      effectiveRateVndPerKwh: rate,
      breakdown: [
        {
          label: `Giá cố định (${Math.round(rate).toLocaleString('vi-VN')} ₫/kWh)`,
          kwh: safeKwh,
          unitPricePreVat: baseRate,
          unitPriceWithVat: rate,
          costVnd: total,
        },
      ],
    };
  }

  const tiers = getTiersForMode(settings.tariffMode);
  const baseline = Math.max(0, settings.householdBaselineKwh);
  const vatMult = 1 + Math.max(0, settings.vatPercent) / 100;

  if (baseline <= 0) {
    return calculateProgressiveBill(safeKwh, tiers, settings.vatPercent);
  }

  // Marginal slice across tiers from [baseline, baseline + safeKwh]
  const start = baseline;
  const end = baseline + safeKwh;
  let prevBound = 0;
  let preVatVnd = 0;
  const breakdown: TierBreakdownItem[] = [];

  for (const tier of tiers) {
    const upper = tier.upToKwh ?? Infinity;
    const overlapStart = Math.max(start, prevBound);
    const overlapEnd = Math.min(end, upper);
    const slice = Math.max(0, overlapEnd - overlapStart);
    if (slice > 0) {
      const slicePre = slice * tier.priceVnd;
      preVatVnd += slicePre;
      breakdown.push({
        label: tier.label,
        kwh: slice,
        unitPricePreVat: tier.priceVnd,
        unitPriceWithVat: tier.priceVnd * vatMult,
        costVnd: slicePre * vatMult,
      });
    }
    prevBound = upper;
    if (prevBound >= end) break;
  }

  const totalVnd = preVatVnd * vatMult;
  const vatVnd = totalVnd - preVatVnd;
  const fallbackTier = tiers.find((t) => t.upToKwh === null || start < t.upToKwh) ?? tiers[tiers.length - 1];
  const effectiveRateVndPerKwh = safeKwh > 0 ? totalVnd / safeKwh : fallbackTier.priceVnd * vatMult;

  return {
    kwh: safeKwh,
    preVatVnd,
    vatVnd,
    totalVnd,
    effectiveRateVndPerKwh,
    breakdown,
  };
}

/**
 * Đơn giá biên tức thời (VNĐ/kWh) tại điểm tiêu thụ hiện tại trong tháng.
 */
export function getMarginalRateVndPerKwh(monthPcKwh: number, settings: AppSettings): number {
  if (settings.tariffMode === 'fixed') {
    const baseRate = Math.max(0, settings.fixedRateVnd);
    if (settings.enterprise?.appMode === 'enterprise_employee') {
      return baseRate * (1 + Math.max(0, settings.vatPercent) / 100);
    }
    return baseRate;
  }
  const tiers = getTiersForMode(settings.tariffMode);
  const pos = Math.max(0, settings.householdBaselineKwh) + Math.max(0, monthPcKwh);
  const vatMult = 1 + Math.max(0, settings.vatPercent) / 100;
  const activeTier = tiers.find((t) => t.upToKwh === null || pos < t.upToKwh) ?? tiers[tiers.length - 1];
  return activeTier.priceVnd * vatMult;
}

/**
 * Quy đổi nhanh một lượng điện nhỏ (theo giờ / theo ngày / theo app) sang tiền điện
 * sử dụng đơn giá hiệu dụng trung bình dự kiến tháng này.
 */
export function kwhToVnd(kwh: number, effectiveRateVndPerKwh: number): number {
  return Math.max(0, kwh) * Math.max(0, effectiveRateVndPerKwh);
}

function daysBetweenDateKeys(startKey: string, endKey: string): number {
  const [sy, sm, sd] = startKey.split('-').map(Number);
  const [ey, em, ed] = endKey.split('-').map(Number);
  if (!sy || !sm || !sd || !ey || !em || !ed) return 0;
  const sUtc = Date.UTC(sy, sm - 1, sd);
  const eUtc = Date.UTC(ey, em - 1, ed);
  return Math.round((eUtc - sUtc) / 86_400_000);
}

export interface ForecastSummary {
  avgWattsWhenOn: number;
  avgDailyHours: number;
  avgDailyKwh: number;
  avgDailyCostVnd: number;
  daysInMonth: number;
  daysRemaining: number;
  daysInYear: number;
  untrackedDaysBeforeStart: number;
  trackedStartDateKey: string | null;
  projectedRemainingKwh: number;
  projectedRemainingCostVnd: number;
  projectedMonthlyKwh: number;
  projectedMonthlyBill: BillCalculation;
  steadyStateMonthlyKwh: number;
  steadyStateMonthlyBill: BillCalculation;
  projectedYearlyKwh: number;
  projectedYearlyCostVnd: number;
  isExtrapolatedFromShortSample: boolean;
}

export function computeForecast(params: {
  completedDays: Array<{
    date?: string;
    kwh: number;
    activeSec: number;
    sumWatts: number;
    samples: number;
    sleepKwh?: number;
    sleepSec?: number;
  }>;
  todayKwh: number;
  todayActiveSec: number;
  todayAvgWatts: number;
  todaySleepKwh?: number;
  liveWallWatts: number;
  settings: AppSettings;
  now?: Date;
  daysInCycle?: number;
  billingCycle?: BillingCycleRange;
  actualMonthKwh?: number;
  earliestTrackedDateKey?: string | null;
}): ForecastSummary {
  const {
    completedDays,
    todayKwh,
    todayActiveSec,
    todayAvgWatts,
    todaySleepKwh = 0,
    liveWallWatts,
    settings,
    now = new Date(),
    daysInCycle,
    billingCycle,
    actualMonthKwh,
    earliestTrackedDateKey,
  } = params;

  const year = now.getFullYear();
  const cycle = billingCycle ?? getCurrentBillingCycle(now, settings.billingStartDay);
  const todayKey = toDateKey(now);
  const daysInMonth =
    daysInCycle && daysInCycle >= 28 && daysInCycle <= 31
      ? daysInCycle
      : cycle.daysInCycle;
  const daysRemaining = cycle.daysRemaining;
  const daysInYear = isLeapYear(year) ? 366 : 365;

  // Determine when tracking actually began so untracked days before installation
  // are neither silently treated as "0 kWh vacation days" nor invisibly added to this month's bill.
  const datedCompleted = completedDays.filter((d): d is typeof d & { date: string } =>
    Boolean(d.date && d.date < todayKey)
  );
  const derivedEarliest = datedCompleted
    .filter((d) => d.kwh > 0.005 || d.activeSec >= 60)
    .map((d) => d.date)
    .sort()[0] ?? null;
  const earliestKey = earliestTrackedDateKey ?? derivedEarliest;

  let untrackedDaysBeforeStart = 0;
  let trackedStartDateKey: string | null = cycle.startDateKey;
  if (earliestKey) {
    if (earliestKey <= cycle.startDateKey) {
      untrackedDaysBeforeStart = 0;
      trackedStartDateKey = cycle.startDateKey;
    } else if (earliestKey <= todayKey) {
      untrackedDaysBeforeStart = Math.max(0, daysBetweenDateKeys(cycle.startDateKey, earliestKey));
      trackedStartDateKey = earliestKey;
    } else {
      untrackedDaysBeforeStart = Math.max(0, cycle.daysElapsed - 1);
      trackedStartDateKey = todayKey;
    }
  } else {
    untrackedDaysBeforeStart = Math.max(0, cycle.daysElapsed - 1);
    trackedStartDateKey = todayKey;
  }

  const validFullDays = completedDays.filter((d) => d.activeSec >= 3600 && d.kwh > 0.02);

  let avgWattsWhenOn = todayAvgWatts > 1 ? todayAvgWatts : Math.max(10, liveWallWatts);
  let avgDailyHours = settings.assumedDailyHoursForForecast;
  let avgDailyKwh = (avgWattsWhenOn * avgDailyHours) / 1000;
  let isExtrapolated = true;

  if (datedCompleted.length >= 1 && earliestKey && earliestKey < todayKey) {
    // Use calendar-day span denominator so PC-off days after tracking started are counted accurately.
    const completedCycleDaysCount = Math.max(0, cycle.daysElapsed - 1);
    const useCurrentCycleWindow = untrackedDaysBeforeStart === 0 && completedCycleDaysCount >= 3;

    const thirtyDaysAgoDate = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 30);
    const thirtyDaysAgoKey = toDateKey(thirtyDaysAgoDate);
    const windowStartKey = useCurrentCycleWindow
      ? cycle.startDateKey
      : earliestKey > thirtyDaysAgoKey
        ? earliestKey
        : thirtyDaysAgoKey;

    const spanDays = Math.max(1, daysBetweenDateKeys(windowStartKey, todayKey));
    const windowDays = datedCompleted.filter((d) => d.date >= windowStartKey && d.date < todayKey);

    const totalKwh = windowDays.reduce((a, d) => a + d.kwh, 0);
    const totalActiveKwh = windowDays.reduce((a, d) => a + activeKwhOf(d.kwh, d.sleepKwh), 0);
    const totalHours = windowDays.reduce((a, d) => a + d.activeSec / 3600, 0);
    const totalW = windowDays.reduce((a, d) => a + d.sumWatts, 0);
    const totalSamples = windowDays.reduce((a, d) => a + d.samples, 0);
    if (totalHours > 0 && totalActiveKwh > 0) {
      avgWattsWhenOn = (totalActiveKwh * 1000) / totalHours;
    } else if (totalSamples > 0) {
      avgWattsWhenOn = totalW / totalSamples;
    }

    avgDailyHours = totalHours / spanDays;
    avgDailyKwh = totalKwh / spanDays;
    isExtrapolated = false;
  } else if (validFullDays.length >= 1) {
    const totalKwh = validFullDays.reduce((a, d) => a + d.kwh, 0);
    const totalActiveKwh = validFullDays.reduce((a, d) => a + activeKwhOf(d.kwh, d.sleepKwh), 0);
    const totalHours = validFullDays.reduce((a, d) => a + d.activeSec / 3600, 0);
    const totalW = validFullDays.reduce((a, d) => a + d.sumWatts, 0);
    const totalSamples = validFullDays.reduce((a, d) => a + d.samples, 0);
    if (totalHours > 0 && totalActiveKwh > 0) {
      avgWattsWhenOn = (totalActiveKwh * 1000) / totalHours;
    } else if (totalSamples > 0) {
      avgWattsWhenOn = totalW / totalSamples;
    }

    avgDailyHours = totalHours / validFullDays.length;
    avgDailyKwh = totalKwh / validFullDays.length;
    isExtrapolated = false;
  } else if (todayActiveSec >= 1800) {
    const observedHours = todayActiveSec / 3600;
    const safeSleepKwh = Math.max(0, todaySleepKwh);
    avgDailyHours = Math.max(observedHours, settings.assumedDailyHoursForForecast);
    avgDailyKwh = Math.max(todayKwh, (avgWattsWhenOn * avgDailyHours) / 1000 + safeSleepKwh);
    isExtrapolated = observedHours < 4;
  }

  // Full-month steady-state run-rate (what a complete 28/29/30/31-day month costs at current daily pace)
  const steadyStateMonthlyKwh = avgDailyKwh * daysInMonth;
  const steadyStateMonthlyBill = calculatePcElectricityCost(steadyStateMonthlyKwh, settings);

  // Projected end-of-cycle total = actual recorded this month + physically-capped rest of today + remaining full days
  let projectedRemainingKwh = 0;
  let projectedRemainingCostVnd = 0;
  let projectedMonthlyKwh = steadyStateMonthlyKwh;
  let projectedMonthlyBill = steadyStateMonthlyBill;

  if (actualMonthKwh !== undefined) {
    const safeActual = Math.max(0, actualMonthKwh);
    const hoursLeftToday = Math.max(0, 24 - (now.getHours() + now.getMinutes() / 60));
    const maxPossibleRestOfTodayKwh = (avgWattsWhenOn * hoursLeftToday) / 1000;
    const remainingTodayKwh = Math.min(
      Math.max(0, avgDailyKwh - Math.max(0, todayKwh)),
      maxPossibleRestOfTodayKwh
    );
    projectedRemainingKwh = remainingTodayKwh + daysRemaining * avgDailyKwh;
    projectedMonthlyKwh = safeActual + projectedRemainingKwh;
    projectedMonthlyBill = calculatePcElectricityCost(projectedMonthlyKwh, settings);
    const actualBill = calculatePcElectricityCost(safeActual, settings);
    projectedRemainingCostVnd = Math.max(0, projectedMonthlyBill.totalVnd - actualBill.totalVnd);
  }

  const avgDailyCostVnd =
    projectedMonthlyKwh > 0
      ? kwhToVnd(avgDailyKwh, projectedMonthlyBill.effectiveRateVndPerKwh)
      : steadyStateMonthlyBill.totalVnd / daysInMonth;

  // Sum exact calendar months of the current year (31, 28/29, 31, 30, ...) under the progressive tariff
  let projectedYearlyKwh = 0;
  let projectedYearlyCostVnd = 0;
  for (let m = 0; m < 12; m++) {
    const mDays = getDaysInMonth(year, m);
    const mKwh = avgDailyKwh * mDays;
    projectedYearlyKwh += mKwh;
    projectedYearlyCostVnd += calculatePcElectricityCost(mKwh, settings).totalVnd;
  }

  return {
    avgWattsWhenOn,
    avgDailyHours,
    avgDailyKwh,
    avgDailyCostVnd,
    daysInMonth,
    daysRemaining,
    daysInYear,
    untrackedDaysBeforeStart,
    trackedStartDateKey,
    projectedRemainingKwh,
    projectedRemainingCostVnd,
    projectedMonthlyKwh,
    projectedMonthlyBill,
    steadyStateMonthlyKwh,
    steadyStateMonthlyBill,
    projectedYearlyKwh,
    projectedYearlyCostVnd,
    isExtrapolatedFromShortSample: isExtrapolated,
  };
}
