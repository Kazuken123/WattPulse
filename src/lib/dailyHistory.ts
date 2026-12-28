import type { DayRecord } from '../types/telemetry';
import { formatLocalDateKey } from './format';
import { activeAvgWatts } from './sleepEnergy';
import { kwhToVnd } from './tariff';

const VI_WEEKDAY_SHORT = ['CN', 'T2', 'T3', 'T4', 'T5', 'T6', 'T7'];
const VI_WEEKDAY_FULL = ['CN', 'T2', 'T3', 'T4', 'T5', 'T6', 'T7'];

export function parseLocalDateKey(dateKey: string): Date {
  const [y, m, d] = dateKey.split('-').map(Number);
  return new Date(y || 2026, (m || 1) - 1, d || 1);
}

export function shiftDateKey(dateKey: string, deltaDays: number): string {
  const dt = parseLocalDateKey(dateKey);
  dt.setDate(dt.getDate() + deltaDays);
  return formatLocalDateKey(dt);
}

export function getMondayOfWeek(dateKey: string): string {
  const dt = parseLocalDateKey(dateKey);
  // JS getDay(): Sun=0, Mon=1..Sat=6 -> daysSinceMonday: Mon=0..Sun=6
  const daysSinceMonday = (dt.getDay() + 6) % 7;
  dt.setDate(dt.getDate() - daysSinceMonday);
  return formatLocalDateKey(dt);
}

export function formatDayMonthPadded(dateKey: string): string {
  const dt = parseLocalDateKey(dateKey);
  const dd = String(dt.getDate()).padStart(2, '0');
  const mm = String(dt.getMonth() + 1).padStart(2, '0');
  return `${dd}/${mm}`;
}

export interface DailySummaryItem {
  date: string;
  weekdayShort: string;
  weekdayFull: string;
  dayMonth: string;
  fullDateLabel: string; // e.g. "25/12/2026"
  relativeBadge: 'Hôm nay' | 'Hôm qua' | null;
  kwh: number;
  costVnd: number;
  activeSec: number;
  sleepSec: number;
  sleepKwh: number;
  avgWatts: number;
  peakWatts: number;
  savedKwh: number;
  hasData: boolean;
  isToday: boolean;
  isYesterday: boolean;
  isFuture: boolean;
  isBeforeFirstRecord: boolean;
}

/**
 * Finds the earliest recorded date key across `days`, or `null` when no day has readings yet.
 */
export function findEarliestRecordedDateKey(
  days: DayRecord[],
  todayKey?: string,
  hasLiveTodayData = false
): string | null {
  const earliest = days
    .filter((d) => d.kwh > 0.0001 || d.activeSec >= 10 || (d.sleepSec ?? 0) >= 60)
    .map((d) => d.date)
    .sort()[0];
  if (earliest) return earliest;
  return hasLiveTodayData && todayKey ? todayKey : null;
}

/**
 * Distinguishes future days, days prior to the computer's first recorded appearance,
 * and gaps after the first recorded day.
 */
export function getEmptyDayStatusLabel(item: {
  isFuture: boolean;
  isBeforeFirstRecord?: boolean;
}): string {
  if (item.isFuture) return 'Chưa tới';
  if (item.isBeforeFirstRecord) return 'Máy tính chưa xuất hiện';
  return 'Chưa có dữ liệu';
}

export interface CalendarWeekSummary {
  weekOffset: number; // 0 = this week, -1 = last week, ...
  startDateKey: string; // Monday YYYY-MM-DD
  endDateKey: string; // Sunday YYYY-MM-DD
  title: string; // "Tuần này", "Tuần trước", "2 tuần trước", ...
  rangeLabel: string; // "21/12 – 27/12"
  days: DailySummaryItem[]; // Always 7 items: Mon (T2) -> Sun (CN)
  totalKwh: number;
  totalCostVnd: number;
  totalActiveSec: number;
  activeDaysCount: number;
  avgDayKwh: number;
  avgDayCostVnd: number;
}

function buildDailySummaryItem(params: {
  dateKey: string;
  todayKey: string;
  yesterdayKey: string;
  earliestTrackedDateKey?: string | null;
  rec?: DayRecord;
  effectiveRateVndPerKwh: number;
  liveTodayKwh?: number;
  liveTodayCostVnd?: number;
  liveTodayActiveSec?: number;
  liveWallWatts?: number;
}): DailySummaryItem {
  const {
    dateKey,
    todayKey,
    yesterdayKey,
    earliestTrackedDateKey = null,
    rec,
    effectiveRateVndPerKwh,
    liveTodayKwh,
    liveTodayCostVnd,
    liveTodayActiveSec,
    liveWallWatts,
  } = params;

  const dt = parseLocalDateKey(dateKey);
  const dow = dt.getDay();
  const dd = String(dt.getDate()).padStart(2, '0');
  const mm = String(dt.getMonth() + 1).padStart(2, '0');
  const yyyy = dt.getFullYear();

  const isToday = dateKey === todayKey;
  const isYesterday = dateKey === yesterdayKey;
  const isFuture = dateKey > todayKey;

  const rawKwh = rec?.kwh ?? 0;
  const kwh = isToday ? Math.max(rawKwh, liveTodayKwh ?? 0) : rawKwh;
  const costVnd =
    isToday && liveTodayCostVnd !== undefined && liveTodayCostVnd > 0
      ? Math.max(kwhToVnd(kwh, effectiveRateVndPerKwh), liveTodayCostVnd)
      : kwhToVnd(kwh, effectiveRateVndPerKwh);

  const activeSec = isToday
    ? Math.max(rec?.activeSec ?? 0, liveTodayActiveSec ?? 0)
    : rec?.activeSec ?? 0;
  const sleepSec = rec?.sleepSec ?? 0;
  const sleepKwh = rec?.sleepKwh ?? 0;

  // Exclude sleep_kwh from active average watts so short-wake days never explode!
  const avgWatts =
    activeAvgWatts(kwh, sleepKwh, activeSec) ??
    (rec && rec.samples > 0
      ? rec.sumWatts / rec.samples
      : isToday && (liveWallWatts ?? 0) > 0
        ? liveWallWatts ?? 0
        : 0);

  const peakWatts = Math.max(rec?.peakWatts ?? 0, isToday ? liveWallWatts ?? 0 : 0);
  const savedKwh = rec?.savedKwh ?? 0;
  const hasData = !isFuture && (kwh > 0.0001 || activeSec >= 10 || sleepSec >= 60);
  const isBeforeFirstRecord =
    !isFuture &&
    !hasData &&
    earliestTrackedDateKey !== null &&
    dateKey < earliestTrackedDateKey;

  return {
    date: dateKey,
    weekdayShort: VI_WEEKDAY_SHORT[dow] ?? '',
    weekdayFull: VI_WEEKDAY_FULL[dow] ?? '',
    dayMonth: `${dd}/${mm}`,
    fullDateLabel: `${dd}/${mm}/${yyyy}`,
    relativeBadge: isToday ? 'Hôm nay' : isYesterday ? 'Hôm qua' : null,
    kwh,
    costVnd,
    activeSec,
    sleepSec,
    sleepKwh,
    avgWatts,
    peakWatts,
    savedKwh,
    hasData,
    isToday,
    isYesterday,
    isFuture,
    isBeforeFirstRecord,
  };
}

/**
 * Returns the minimum (most negative) weekOffset reachable from history.days
 * so the user can step back to every recorded week without scrolling into empty history.
 */
export function getMinWeekOffset(days: DayRecord[], todayKey: string): number {
  const earliest = days
    .filter((d) => d.kwh > 0.0001 || d.activeSec >= 10 || (d.sleepSec ?? 0) >= 60)
    .map((d) => d.date)
    .sort()[0];
  if (!earliest || earliest >= todayKey) return 0;

  const curMon = parseLocalDateKey(getMondayOfWeek(todayKey));
  const firstMon = parseLocalDateKey(getMondayOfWeek(earliest));
  const diffDays = Math.round(
    (Date.UTC(firstMon.getFullYear(), firstMon.getMonth(), firstMon.getDate()) -
      Date.UTC(curMon.getFullYear(), curMon.getMonth(), curMon.getDate())) /
      86_400_000
  );
  return Math.min(0, Math.floor(diffDays / 7));
}

/**
 * Builds a Monday -> Sunday (T2 -> CN) calendar week summary for `weekOffset`
 * (0 = current week, -1 = previous week, etc.).
 */
export function buildCalendarWeekSummary(params: {
  days: DayRecord[];
  todayKey: string;
  weekOffset: number;
  effectiveRateVndPerKwh: number;
  liveTodayKwh?: number;
  liveTodayCostVnd?: number;
  liveTodayActiveSec?: number;
  liveWallWatts?: number;
}): CalendarWeekSummary {
  const {
    days,
    todayKey,
    weekOffset,
    effectiveRateVndPerKwh,
    liveTodayKwh,
    liveTodayCostVnd,
    liveTodayActiveSec,
    liveWallWatts,
  } = params;

  const safeOffset = Math.min(0, Math.trunc(weekOffset));
  const yesterdayKey = shiftDateKey(todayKey, -1);
  const currentMonday = getMondayOfWeek(todayKey);
  const startDateKey = shiftDateKey(currentMonday, safeOffset * 7);
  const endDateKey = shiftDateKey(startDateKey, 6);

  const dayMap = new Map(days.map((d) => [d.date, d]));
  const earliestTrackedDateKey = findEarliestRecordedDateKey(
    days,
    todayKey,
    (liveTodayKwh ?? 0) > 0.0001 || (liveTodayActiveSec ?? 0) >= 10
  );
  const weekDays: DailySummaryItem[] = [];

  for (let i = 0; i < 7; i++) {
    const dk = shiftDateKey(startDateKey, i);
    weekDays.push(
      buildDailySummaryItem({
        dateKey: dk,
        todayKey,
        yesterdayKey,
        earliestTrackedDateKey,
        rec: dayMap.get(dk),
        effectiveRateVndPerKwh,
        liveTodayKwh,
        liveTodayCostVnd,
        liveTodayActiveSec,
        liveWallWatts,
      })
    );
  }

  const totalKwh = weekDays.reduce((acc, d) => acc + d.kwh, 0);
  const totalCostVnd = weekDays.reduce((acc, d) => acc + d.costVnd, 0);
  const totalActiveSec = weekDays.reduce((acc, d) => acc + d.activeSec, 0);
  const activeDaysCount = weekDays.filter((d) => d.hasData).length;
  const avgDayKwh = activeDaysCount > 0 ? totalKwh / activeDaysCount : 0;
  const avgDayCostVnd = activeDaysCount > 0 ? totalCostVnd / activeDaysCount : 0;

  const title =
    safeOffset === 0
      ? 'Tuần này'
      : safeOffset === -1
        ? 'Tuần trước'
        : `${Math.abs(safeOffset)} tuần trước`;

  return {
    weekOffset: safeOffset,
    startDateKey,
    endDateKey,
    title,
    rangeLabel: `${formatDayMonthPadded(startDateKey)} – ${formatDayMonthPadded(endDateKey)}`,
    days: weekDays,
    totalKwh,
    totalCostVnd,
    totalActiveSec,
    activeDaysCount,
    avgDayKwh,
    avgDayCostVnd,
  };
}

/**
 * Builds the descending list of previous recorded days (`date < todayKey`),
 * always starting with yesterday (`today - 1`) first even if empty, followed by all prior recorded days.
 */
export function buildPreviousDaysList(params: {
  days: DayRecord[];
  todayKey: string;
  effectiveRateVndPerKwh: number;
}): DailySummaryItem[] {
  const { days, todayKey, effectiveRateVndPerKwh } = params;
  const yesterdayKey = shiftDateKey(todayKey, -1);

  const dayMap = new Map<string, DayRecord>();
  for (const d of days) {
    if (d.date < todayKey && (d.kwh > 0.0001 || d.activeSec >= 10)) {
      dayMap.set(d.date, d);
    }
  }

  // Always include yesterday at the top so the user can check yesterday immediately
  const keys = new Set<string>(dayMap.keys());
  keys.add(yesterdayKey);

  const sortedDesc = Array.from(keys).sort((a, b) => (a < b ? 1 : a > b ? -1 : 0));
  const earliestTrackedDateKey = findEarliestRecordedDateKey(days, todayKey);

  return sortedDesc.map((dateKey) =>
    buildDailySummaryItem({
      dateKey,
      todayKey,
      yesterdayKey,
      earliestTrackedDateKey,
      rec: dayMap.get(dateKey),
      effectiveRateVndPerKwh,
    })
  );
}

/**
 * Formats the dynamic label for the `< [label] >` day stepper:
 * - Today -> "Hôm nay"
 * - Same year past day -> "Thứ 6, 25/12", "Chủ Nhật, 20/12", ...
 * - Different year past day -> "Thứ 5, 25/12/2025"
 */
export function formatDayStepperLabel(dateKey: string, todayKey: string): string {
  if (dateKey === todayKey) return 'Hôm nay';
  const dt = parseLocalDateKey(dateKey);
  const todayDt = parseLocalDateKey(todayKey);
  const weekday = VI_WEEKDAY_FULL[dt.getDay()] ?? '';
  const dm = formatDayMonthPadded(dateKey);
  if (dt.getFullYear() !== todayDt.getFullYear()) {
    return `${weekday}, ${dm}/${dt.getFullYear()}`;
  }
  return `${weekday}, ${dm}`;
}

export interface CalendarCellItem {
  dateKey: string;
  dayOfMonth: number;
  weekdayFull: string;
  fullDateLabel: string; // dd/mm/yyyy
  inCurrentMonth: boolean;
  isToday: boolean;
  isYesterday: boolean;
  isFuture: boolean;
  isBeforeFirstRecord: boolean;
  hasData: boolean;
  kwh: number;
  costVnd: number;
}

/**
 * Builds a Monday-first (T2..CN) visual month calendar grid (35 or 42 cells)
 * for `(year, monthIndex0)`, annotating each cell with recorded kWh/VND and
 * whether the PC had recorded activity on that date.
 */
export function buildMonthCalendarGrid(params: {
  year: number;
  monthIndex0: number; // 0..11
  todayKey: string;
  days: DayRecord[];
  effectiveRateVndPerKwh: number;
  liveTodayKwh?: number;
  liveTodayCostVnd?: number;
}): CalendarCellItem[] {
  const {
    year,
    monthIndex0,
    todayKey,
    days,
    effectiveRateVndPerKwh,
    liveTodayKwh,
    liveTodayCostVnd,
  } = params;

  const yesterdayKey = shiftDateKey(todayKey, -1);
  const dayMap = new Map(days.map((d) => [d.date, d]));
  const earliestTrackedDateKey = findEarliestRecordedDateKey(
    days,
    todayKey,
    (liveTodayKwh ?? 0) > 0.0001
  );

  const firstOfMonth = new Date(year, monthIndex0, 1);
  const daysInMonth = new Date(year, monthIndex0 + 1, 0).getDate();
  const leadingEmpty = (firstOfMonth.getDay() + 6) % 7; // Mon=0 .. Sun=6
  const totalCells = Math.ceil((leadingEmpty + daysInMonth) / 7) * 7;

  const gridStart = new Date(year, monthIndex0, 1 - leadingEmpty);
  const cells: CalendarCellItem[] = [];

  for (let i = 0; i < totalCells; i++) {
    const dt = new Date(
      gridStart.getFullYear(),
      gridStart.getMonth(),
      gridStart.getDate() + i
    );
    const dateKey = formatLocalDateKey(dt);
    const inCurrentMonth =
      dt.getFullYear() === year && dt.getMonth() === monthIndex0;
    const isToday = dateKey === todayKey;
    const isYesterday = dateKey === yesterdayKey;
    const isFuture = dateKey > todayKey;

    const rec = dayMap.get(dateKey);
    const rawKwh = rec?.kwh ?? 0;
    const kwh = isToday ? Math.max(rawKwh, liveTodayKwh ?? 0) : rawKwh;
    const costVnd =
      isToday && liveTodayCostVnd !== undefined && liveTodayCostVnd > 0
        ? Math.max(kwhToVnd(kwh, effectiveRateVndPerKwh), liveTodayCostVnd)
        : kwhToVnd(kwh, effectiveRateVndPerKwh);
    const activeSec = rec?.activeSec ?? 0;
    const hasData = !isFuture && (isToday ? kwh > 0.0001 || activeSec >= 10 || (liveTodayKwh ?? 0) > 0 : kwh > 0.0001 || activeSec >= 10);
    const isBeforeFirstRecord =
      !isFuture &&
      !hasData &&
      earliestTrackedDateKey !== null &&
      dateKey < earliestTrackedDateKey;

    const dd = String(dt.getDate()).padStart(2, '0');
    const mm = String(dt.getMonth() + 1).padStart(2, '0');

    cells.push({
      dateKey,
      dayOfMonth: dt.getDate(),
      weekdayFull: VI_WEEKDAY_FULL[dt.getDay()] ?? '',
      fullDateLabel: `${dd}/${mm}/${dt.getFullYear()}`,
      inCurrentMonth,
      isToday,
      isYesterday,
      isFuture,
      isBeforeFirstRecord,
      hasData,
      kwh,
      costVnd,
    });
  }

  return cells;
}

/**
 * Builds the quick-pick day list starting with "Hôm nay" followed by all previous days
 * in descending order so the user can jump directly to Today or any prior weekday.
 */
export function buildDayPickerOptions(params: {
  days: DayRecord[];
  todayKey: string;
  effectiveRateVndPerKwh: number;
  liveTodayKwh?: number;
  liveTodayCostVnd?: number;
  liveTodayActiveSec?: number;
  liveWallWatts?: number;
}): DailySummaryItem[] {
  const {
    days,
    todayKey,
    effectiveRateVndPerKwh,
    liveTodayKwh,
    liveTodayCostVnd,
    liveTodayActiveSec,
    liveWallWatts,
  } = params;

  const yesterdayKey = shiftDateKey(todayKey, -1);
  const todayRec = days.find((d) => d.date === todayKey);
  const todayItem = buildDailySummaryItem({
    dateKey: todayKey,
    todayKey,
    yesterdayKey,
    rec: todayRec,
    effectiveRateVndPerKwh,
    liveTodayKwh,
    liveTodayCostVnd,
    liveTodayActiveSec,
    liveWallWatts,
  });

  const pastItems = buildPreviousDaysList({
    days,
    todayKey,
    effectiveRateVndPerKwh,
  });

  return [todayItem, ...pastItems];
}

/**
 * Computes the earliest recorded date key (for bounding previous-day navigation).
 */
export function getEarliestRecordedDateKey(days: DayRecord[], todayKey: string): string {
  const earliest = days
    .filter((d) => d.kwh > 0.0001 || d.activeSec >= 10 || (d.sleepSec ?? 0) >= 60)
    .map((d) => d.date)
    .sort()[0];
  if (!earliest) return shiftDateKey(todayKey, -1);
  return earliest < todayKey ? earliest : shiftDateKey(todayKey, -1);
}
