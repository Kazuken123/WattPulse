import { useCallback, useEffect, useRef, useMemo, useState } from 'react';
import type {
  AppSettings,
  CategoryWatts,
  DayRecord,
  HistoryPayload,
  LiveSnapshot,
} from '../types/telemetry';
import {
  calculatePcElectricityCost,
  computeForecast,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
  kwhToVnd,
} from '../lib/tariff';
import {
  allocateLargestRemainder,
  formatDurationVi,
  formatKwh,
  formatLocalDateKey,
  formatShortDayLabel,
  formatVnd,
  formatWatts,
} from '../lib/format';
import {
  computeBudgetProgress,
  DEFAULT_BUDGET_SETTINGS,
  DEFAULT_POWER_AUTOMATION,
  resolveTodayBudgetCardState,
} from '../lib/powerModes';
import {
  describeIdlePolicyHeadlineVi,
  formatCountdownMmSs,
  normalizeIdlePolicy,
} from '../lib/idlePolicy';
import {
  computeWeeklyKeepAwakeMinutes,
  formatTimetableDurationVi,
} from '../lib/keepAwakeTimetable';
import type { PowerNavigationFocus } from './PowerBudgetView';
import { activeAvgWatts, activeKwhOf } from '../lib/sleepEnergy';
import { AnimatedNumber } from '../components/AnimatedNumber';
import {
  ScreenTimeChart,
  chartColors,
  type ChartBarDatum,
  type MetricMode,
} from '../components/ScreenTimeChart';
import {
  AppUsageList,
  type AppSortMode,
  aggregateAppUsage,
} from '../components/AppUsageList';
import { LiveRunningAppsCard } from '../components/LiveRunningAppsCard';
import { DailyHistoryCard } from '../components/DailyHistoryCard';
import { HourActivityDetail } from '../components/HourActivityDetail';
import { DayCalendarPicker } from '../components/DayCalendarPicker';
import { ForecastCard } from '../components/ForecastCard';
import { SavingsComparisonCard } from '../components/SavingsComparisonCard';
import {
  findEarliestRecordedDateKey,
  formatDayStepperLabel,
  parseLocalDateKey,
  shiftDateKey,
} from '../lib/dailyHistory';
import {
  Button,
  NoticeBanner,
  Popover,
  ProgressBar,
  SegmentedControl,
  SurfaceCard,
  UiIcon,
} from '../ui';

export type TimeframeMode = 'today' | 'hourly' | 'daily' | 'month';
type OverviewAppScope = 'hour' | 'today' | 'month' | 'year';

interface OverviewViewProps {
  snapshot: LiveSnapshot | null;
  history: HistoryPayload;
  settings: AppSettings;
  metricMode: MetricMode;
  onMetricModeChange: (m: MetricMode) => void;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
  onNavigate: (
    tab: 'overview' | 'power' | 'hardware' | 'apps' | 'settings',
    options?: { powerFocus?: PowerNavigationFocus }
  ) => void;
}

export function OverviewView({
  snapshot,
  history,
  settings,
  metricMode,
  onMetricModeChange,
  onUpdateSettings,
  onNavigate,
}: OverviewViewProps) {
  const [timeframe, setTimeframe] = useState<TimeframeMode>('today');
  const [appSort, setAppSort] = useState<AppSortMode>('power');
  const [appScope, setAppScope] = useState<OverviewAppScope>('today');
  const [drilledDate, setDrilledDate] = useState<string | null>(null);
  const [selectedHour, setSelectedHour] = useState<{ date: string; hour: number } | null>(null);
  const [dayPickerOpen, setDayPickerOpen] = useState(false);
  const [syncMenuOpen, setSyncMenuOpen] = useState(false);
  const [syncingMode, setSyncingMode] = useState<'quick' | 'srum' | null>(null);
  const [syncNotice, setSyncNotice] = useState<string | null>(null);

  const syncTriggerRef = useRef<HTMLButtonElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const hourPickerRef = useRef<HTMLSelectElement>(null);

  useEffect(() => {
    if (!syncNotice) return;
    const timeout = setTimeout(() => setSyncNotice(null), 6000);
    return () => clearTimeout(timeout);
  }, [syncNotice]);

  const syncHistory = async (mode: 'quick' | 'srum') => {
    setSyncMenuOpen(false);
    setSyncNotice(null);
    setSyncingMode(mode);
    try {
      if (!window.wattpulse) throw new Error();
      if (mode === 'quick') {
        const result = await window.wattpulse.syncTaskManagerQuick();
        setSyncNotice(result.message || 'Đã đồng bộ lịch sử Windows.');
      } else {
        const result = await window.wattpulse.syncTaskManagerSrum();
        setSyncNotice(result.ok ? result.status?.message || 'Đã đồng bộ lịch sử ứng dụng.' :
          result.error || 'Không thể nhập lịch sử ứng dụng.');
      }
    } catch {
      setSyncNotice('Không thể đồng bộ lịch sử Windows. Vui lòng thử lại.');
    } finally {
      setSyncingMode(null);
    }
  };

  const now = new Date();
  const todayKey = formatLocalDateKey(now);
  const curHour = now.getHours();
  const billingCycle = useMemo(
    () => getCurrentBillingCycle(new Date(), settings.billingStartDay),
    [todayKey, settings.billingStartDay]
  );

  const todayRecord: DayRecord | undefined = useMemo(() => {
    return history.days.find((d) => d.date === todayKey);
  }, [history.days, todayKey]);

  const isViewingPastDay = drilledDate !== null && drilledDate !== todayKey;
  const showHourPicker = !isViewingPastDay && timeframe === 'today';
  const activeHour = showHourPicker && selectedHour?.date === todayKey ? selectedHour.hour : null;
  const closeHourDetail = useCallback(() => {
    setSelectedHour(null);
    hourPickerRef.current?.focus({ preventScroll: true });
  }, []);

  useEffect(() => {
    setSelectedHour((selection) => selection?.date === todayKey ? selection : null);
  }, [todayKey]);
  const drilledRecord: DayRecord | undefined = useMemo(() => {
    if (!isViewingPastDay || !drilledDate) return undefined;
    return history.days.find((d) => d.date === drilledDate);
  }, [history.days, isViewingPastDay, drilledDate]);

  const hasSelectedDayData =
    !isViewingPastDay ||
    Boolean(drilledRecord && (drilledRecord.kwh > 0.0001 || drilledRecord.activeSec >= 10));

  const handleSelectDailyDate = useCallback(
    (dateKey: string) => {
      setDayPickerOpen(false);
      setSelectedHour(null);
      if (dateKey === todayKey) {
        setDrilledDate(null);
        setTimeframe('today');
      } else if (dateKey < todayKey) {
        setDrilledDate(dateKey);
      }
    },
    [todayKey]
  );

  // Keep the memoized history grid independent of live sensor updates.
  const showHistoryDay = useCallback((date: string) => {
    handleSelectDailyDate(date);
    headingRef.current?.focus({ preventScroll: true });
    headingRef.current?.closest('main')?.scrollTo(0, 0);
  }, [handleSelectDailyDate]);
  const showChartDay = useCallback((bar: ChartBarDatum) => {
    if (timeframe === 'today' && !isViewingPastDay && bar.clickable && /^h-\d+$/.test(bar.key)) {
      setSelectedHour({ date: todayKey, hour: Number(bar.key.slice(2)) });
    } else if ((timeframe === 'daily' || timeframe === 'month') && bar.clickable) {
      handleSelectDailyDate(bar.key);
    }
  }, [timeframe, isViewingPastDay, todayKey, handleSelectDailyDate]);

  const activeDayKeyForStepper = isViewingPastDay && drilledDate ? drilledDate : todayKey;

  const handleStepDay = useCallback(
    (delta: -1 | 1) => {
      setDayPickerOpen(false);
      setSelectedHour(null);
      const next = shiftDateKey(activeDayKeyForStepper, delta);
      if (next >= todayKey) {
        setDrilledDate(null);
        setTimeframe('today');
      } else {
        setDrilledDate(next);
      }
    },
    [activeDayKeyForStepper, todayKey]
  );

  const handleToggleDayPicker = useCallback(() => {
    setSyncMenuOpen(false);
    setDayPickerOpen((v) => !v);
  }, []);

  const handleCloseDayPicker = useCallback(() => {
    setDayPickerOpen(false);
  }, []);

  // Compute exact current billing cycle (starts day 1 of every month) energy & cost
  const { monthKwhTotal, monthCostTotal } = useMemo(() => {
    const sum = history.days
      .filter((d) => d.date >= billingCycle.startDateKey && d.date <= billingCycle.endDateKey)
      .reduce((acc, d) => acc + d.kwh, 0);
    const totalKwh = Math.max(sum, snapshot?.monthKwh ?? 0);
    const bill = calculatePcElectricityCost(totalKwh, settings);
    return { monthKwhTotal: totalKwh, monthCostTotal: bill.totalVnd };
  }, [history.days, billingCycle.startDateKey, billingCycle.endDateKey, snapshot?.monthKwh, settings]);

  const effectiveRate = useMemo(() => {
    if (monthKwhTotal > 0.01) {
      return calculatePcElectricityCost(monthKwhTotal, settings).effectiveRateVndPerKwh;
    }
    return getMarginalRateVndPerKwh(monthKwhTotal, settings);
  }, [monthKwhTotal, settings]);

  // Forecast & Averages
  const forecastHistory = useMemo(() => {
    const completed = history.days.filter((d) => d.date < todayKey);
    const earliestTrackedDateKey =
      history.days
        .filter((d) => d.kwh > 0.005 || d.activeSec >= 60)
        .map((d) => d.date)
        .sort()[0] ?? null;
    return { completed, earliestTrackedDateKey };
  }, [history.days, todayKey]);

  const forecast = useMemo(() => {
    const todayKwhLive = snapshot?.todayKwh ?? todayRecord?.kwh ?? 0;
    const todayActiveLive = snapshot?.todayActiveSec ?? todayRecord?.activeSec ?? 0;
    const todaySleepKwhLive = snapshot?.todaySleepKwh ?? todayRecord?.sleepKwh ?? 0;
    const todayAvgW =
      activeAvgWatts(todayKwhLive, todaySleepKwhLive, todayActiveLive) ??
      (todayRecord && todayRecord.samples > 0
        ? todayRecord.sumWatts / todayRecord.samples
        : snapshot?.wallWatts ?? 0);

    return computeForecast({
      completedDays: forecastHistory.completed,
      todayKwh: todayKwhLive,
      todayActiveSec: todayActiveLive,
      todayAvgWatts: todayAvgW,
      todaySleepKwh: todaySleepKwhLive,
      liveWallWatts: snapshot?.wallWatts ?? 0,
      settings,
      daysInCycle: billingCycle.daysInCycle,
      billingCycle,
      actualMonthKwh: monthKwhTotal,
      earliestTrackedDateKey: forecastHistory.earliestTrackedDateKey,
    });
  }, [forecastHistory, todayRecord, snapshot?.todayActiveSec, snapshot?.todayKwh, snapshot?.todaySleepKwh, snapshot?.wallWatts, settings, billingCycle, monthKwhTotal]);

  const catToCost = (c: CategoryWatts): CategoryWatts => ({
    compute: kwhToVnd(c.compute, effectiveRate),
    display: kwhToVnd(c.display, effectiveRate),
    peripheral: kwhToVnd(c.peripheral, effectiveRate),
    system: kwhToVnd(c.system, effectiveRate),
  });

  // Build chart data based on timeframe (or drilled day)
  const {
    chartData,
    chartTitle,
    heroKwh,
    heroVnd,
    heroAvgWatts,
    heroSleepSec,
    heroSleepKwh,
    avgLineValue,
    unitKind,
    activeCatKwh,
  } =
    useMemo(() => {
      const targetDay = isViewingPastDay ? drilledRecord : todayRecord;

      // 1. TODAY or DRILLED PAST DAY -> 24 hourly bars (0h..23h)
      if (timeframe === 'today' || isViewingPastDay) {
        const isLiveToday = !isViewingPastDay && snapshot !== null;
        const liveExtraKwh =
          isLiveToday && targetDay
            ? Math.max(0, (snapshot?.todayKwh ?? 0) - targetDay.kwh)
            : isLiveToday && !targetDay
              ? snapshot?.todayKwh ?? 0
              : 0;

        const snapCatSum = snapshot
          ? Math.max(
              0.1,
              snapshot.categoryWatts.compute +
                snapshot.categoryWatts.display +
                snapshot.categoryWatts.peripheral +
                snapshot.categoryWatts.system
            )
          : 1;

        const bars: ChartBarDatum[] = [];
        for (let h = 0; h < 24; h++) {
          const hb = targetDay?.hours[h];
          const isCur = !isViewingPastDay && h === curHour;
          const kwh = (hb?.kwh ?? 0) + (isCur ? liveExtraKwh : 0);
          const cost = kwhToVnd(kwh, effectiveRate);
          const hbActive = hb?.activeSec ?? 0;
          const hbSleepSec = hb?.sleepSec ?? 0;
          const hbSleepKwh = hb?.sleepKwh ?? 0;
          const avgW =
            activeAvgWatts(kwh, hbSleepKwh, hbActive) ??
            (hbActive <= 0 && hbSleepSec > 0 && hbSleepKwh > 0
              ? (hbSleepKwh * 3_600_000) / hbSleepSec
              : hb && hb.samples > 0
                ? hb.sumWatts / hb.samples
                : isCur && isLiveToday
                  ? snapshot?.wallWatts ?? 0
                  : 0);
          const baseCat = hb?.categoryKwh ?? { compute: 0, display: 0, peripheral: 0, system: 0 };
          const cKwh: CategoryWatts =
            isCur && liveExtraKwh > 0 && snapshot
              ? {
                  compute: baseCat.compute + liveExtraKwh * (snapshot.categoryWatts.compute / snapCatSum),
                  display: baseCat.display + liveExtraKwh * (snapshot.categoryWatts.display / snapCatSum),
                  peripheral: baseCat.peripheral + liveExtraKwh * (snapshot.categoryWatts.peripheral / snapCatSum),
                  system: baseCat.system + liveExtraKwh * (snapshot.categoryWatts.system / snapCatSum),
                }
              : baseCat;

          bars.push({
            key: `h-${h}`,
            label: `${String(h).padStart(2, '0')}h`,
            fullTitle: `${String(h).padStart(2, '0')}:00 – ${String(h).padStart(2, '0')}:59`,
            kwh,
            costVnd: cost,
            avgWatts: avgW,
            peakWatts: Math.max(hb?.peakWatts ?? 0, isCur ? snapshot?.wallWatts ?? 0 : 0),
            activeSec: hbActive,
            categoryKwh: cKwh,
            categoryCostVnd: catToCost(cKwh),
            isCurrent: isCur,
            clickable: !isViewingPastDay && timeframe === 'today',
          });
        }

        const nonZero = bars.filter((b) => b.kwh > 0);
        const totalKwh = isLiveToday
          ? Math.max(targetDay?.kwh ?? 0, snapshot?.todayKwh ?? 0)
          : targetDay?.kwh ?? 0;
        const totalActiveSec = isLiveToday
          ? Math.max(targetDay?.activeSec ?? 0, snapshot?.todayActiveSec ?? 0)
          : targetDay?.activeSec ?? 0;
        const totalSleepSec = isLiveToday
          ? Math.max(targetDay?.sleepSec ?? 0, snapshot?.todaySleepSec ?? 0)
          : targetDay?.sleepSec ?? 0;
        const totalSleepKwh = isLiveToday
          ? Math.max(targetDay?.sleepKwh ?? 0, snapshot?.todaySleepKwh ?? 0)
          : targetDay?.sleepKwh ?? 0;
        const totalVnd = isLiveToday
          ? snapshot?.todayCostVnd ?? kwhToVnd(totalKwh, effectiveRate)
          : kwhToVnd(totalKwh, effectiveRate);
        const avgW =
          activeAvgWatts(totalKwh, totalSleepKwh, totalActiveSec) ??
          (totalActiveSec <= 0 && totalSleepSec > 0 && totalSleepKwh > 0
            ? (totalSleepKwh * 3_600_000) / totalSleepSec
            : targetDay && targetDay.samples > 0
              ? targetDay.sumWatts / targetDay.samples
              : isLiveToday
                ? snapshot?.wallWatts ?? 0
                : 0);
        // Align the 24-hour chart TB reference line with the active hourly average rate (avgW / 1000 kWh/h)
        // so sleep-only or partial hours never drag TB far below the displayed average watts.
        const avgKwh =
          totalActiveSec > 0 && avgW > 0
            ? avgW / 1000
            : nonZero.length > 0
              ? nonZero.reduce((a, b) => a + b.kwh, 0) / nonZero.length
              : 0;

        const pastLabel =
          isViewingPastDay && drilledDate
            ? formatDayStepperLabel(drilledDate, todayKey)
            : null;
        return {
          chartData: bars,
          chartTitle: isViewingPastDay
            ? pastLabel
            : 'Hôm nay',
          heroKwh: totalKwh,
          heroVnd: totalVnd,
          heroAvgWatts: avgW,
          heroSleepSec: totalSleepSec,
          heroSleepKwh: totalSleepKwh,
          avgLineValue: metricMode === 'cost' ? kwhToVnd(avgKwh, effectiveRate) : avgKwh,
          unitKind: 'kwh' as const,
          activeCatKwh: bars.reduce((sum, bar) => ({
            compute: sum.compute + bar.categoryKwh.compute,
            display: sum.display + bar.categoryKwh.display,
            peripheral: sum.peripheral + bar.categoryKwh.peripheral,
            system: sum.system + bar.categoryKwh.system,
          }), { compute: 0, display: 0, peripheral: 0, system: 0 }),
        };
      }

      // 2. HOURLY LIVE (Last 60 minutes rolling per-minute bars with sleep/off gaps preserved!)
      if (timeframe === 'hourly') {
        const currentMinute = Math.floor(Date.now() / 60000);
        const minMap = new Map<number, (typeof history.recentMinutes)[number]>();
        for (const m of history.recentMinutes) {
          const slot = Math.floor(m.ts / 60000);
          if (slot > currentMinute - 60 && slot <= currentMinute) {
            minMap.set(slot, m);
          }
        }
        const slots = Array.from(minMap.keys()).sort((a, b) => a - b);
        const startSlot =
          slots.length > 0
            ? Math.max(currentMinute - 59, Math.min(slots[0], currentMinute - 11))
            : currentMinute - 11;
        const bars: ChartBarDatum[] = [];
        for (let slot = startSlot; slot <= currentMinute; slot++) {
          const m = minMap.get(slot);
          const slotDate = new Date(slot * 60000);
          const slotLabel =
            m?.label ||
            `${String(slotDate.getHours()).padStart(2, '0')}:${String(slotDate.getMinutes()).padStart(2, '0')}`;
          if (!m) {
            bars.push({
              key: `m-gap-${slot}`,
              label: slotLabel,
              fullTitle: `Phút ${slotLabel} (nghỉ / tắt máy)`,
              kwh: 0,
              costVnd: 0,
              avgWatts: 0,
              peakWatts: 0,
              activeSec: 0,
              categoryKwh: { compute: 0, display: 0, peripheral: 0, system: 0 },
              categoryCostVnd: { compute: 0, display: 0, peripheral: 0, system: 0 },
              isCurrent: slot === currentMinute,
              clickable: false,
            });
            continue;
          }
          const kwh = m.kwh;
          const cost = kwhToVnd(kwh, effectiveRate);
          const cw = m.categoryWatts;
          const sumW = Math.max(0.1, cw.compute + cw.display + cw.peripheral + cw.system);
          const cKwh: CategoryWatts = {
            compute: (cw.compute / sumW) * kwh,
            display: (cw.display / sumW) * kwh,
            peripheral: (cw.peripheral / sumW) * kwh,
            system: (cw.system / sumW) * kwh,
          };
          bars.push({
            key: `m-${slot}`,
            label: slotLabel,
            fullTitle: `Phút ${slotLabel}`,
            kwh,
            costVnd: cost,
            avgWatts: m.watts,
            peakWatts: m.watts,
            activeSec: 60,
            categoryKwh: cKwh,
            categoryCostVnd: catToCost(cKwh),
            isCurrent: slot === currentMinute,
            clickable: false,
          });
        }

        const activeBars = bars.filter((b) => b.avgWatts > 0);
        const totalKwh = activeBars.reduce((a, b) => a + b.kwh, 0);
        const totalVnd = kwhToVnd(totalKwh, effectiveRate);
        const avgW =
          activeBars.length > 0
            ? activeBars.reduce((a, b) => a + b.avgWatts, 0) / activeBars.length
            : snapshot?.wallWatts ?? 0;
        const avgBarCost =
          activeBars.length > 0 ? totalVnd / activeBars.length : 0;

        const cSum: CategoryWatts = { compute: 0, display: 0, peripheral: 0, system: 0 };
        for (const b of activeBars) {
          cSum.compute += b.categoryKwh.compute;
          cSum.display += b.categoryKwh.display;
          cSum.peripheral += b.categoryKwh.peripheral;
          cSum.system += b.categoryKwh.system;
        }

        return {
          chartData: bars,
          chartTitle: '60 phút qua',
          heroKwh: totalKwh,
          heroVnd: totalVnd,
          heroAvgWatts: avgW,
          heroSleepSec: 0,
          heroSleepKwh: 0,
          avgLineValue: metricMode === 'cost' ? avgBarCost : avgW,
          unitKind: 'watts' as const,
          activeCatKwh: cSum,
        };
      }

      // Daily bars use the same live total and category split as the detail view.
      const isMonth = timeframe === 'month';
      const dateKeys = isMonth ? billingCycle.dateKeys :
        Array.from({ length: 7 }, (_, i) => shiftDateKey(todayKey, i - 6));
      const dayMap = new Map(history.days.map(d => [d.date, d]));
      const categories: CategoryWatts = { compute: 0, display: 0, peripheral: 0, system: 0 };
      const snapCatSum = snapshot
        ? Math.max(
            0.1,
            snapshot.categoryWatts.compute +
              snapshot.categoryWatts.display +
              snapshot.categoryWatts.peripheral +
              snapshot.categoryWatts.system
          )
        : 0;
      let samples = 0;
      let sumWatts = 0;
      let totalRangeActiveSec = 0;
      let totalRangeActiveKwh = 0;
      let totalRangeSleepSec = 0;
      let totalRangeSleepKwh = 0;
      const bars = dateKeys.map((key): ChartBarDatum => {
        const rec = dayMap.get(key);
        const today = key === todayKey;
        const { weekday, dayMonth } = formatShortDayLabel(key);
        const kwh = Math.max(rec?.kwh ?? 0, today ? snapshot?.todayKwh ?? 0 : 0);
        const activeSec = Math.max(rec?.activeSec ?? 0, today ? snapshot?.todayActiveSec ?? 0 : 0);
        const sleepSec = Math.max(rec?.sleepSec ?? 0, today ? snapshot?.todaySleepSec ?? 0 : 0);
        const sleepKwh = Math.max(rec?.sleepKwh ?? 0, today ? snapshot?.todaySleepKwh ?? 0 : 0);
        const activeKwh = activeKwhOf(kwh, sleepKwh);
        const extra = kwh - (rec?.kwh ?? 0);
        const split = { compute: 0, display: 0, peripheral: 0, system: 0 };
        for (const name of Object.keys(split) as (keyof CategoryWatts)[]) {
          const liveShare = snapshot && snapCatSum > 0 ? snapshot.categoryWatts[name] / snapCatSum : 0;
          split[name] = (rec?.categoryKwh[name] ?? 0) + extra * liveShare;
          categories[name] += split[name];
        }
        samples += rec?.samples ?? 0;
        sumWatts += rec?.sumWatts ?? 0;
        totalRangeSleepSec += sleepSec;
        totalRangeSleepKwh += sleepKwh;
        if (activeSec > 0 && activeKwh > 0) {
          totalRangeActiveSec += activeSec;
          totalRangeActiveKwh += activeKwh;
        }
        const dayAvgW =
          activeAvgWatts(kwh, sleepKwh, activeSec) ??
          (rec?.samples
            ? rec.sumWatts / rec.samples
            : today
              ? snapshot?.wallWatts ?? 0
              : 0);
        return {
          key,
          label: isMonth ? key.slice(8) : `${weekday} ${dayMonth}`,
          fullTitle: `${weekday}, ${dayMonth}`,
          kwh,
          costVnd: kwhToVnd(kwh, effectiveRate),
          avgWatts: dayAvgW,
          peakWatts: Math.max(rec?.peakWatts ?? 0, today ? snapshot?.wallWatts ?? 0 : 0),
          activeSec,
          categoryKwh: split,
          categoryCostVnd: catToCost(split),
          isCurrent: today,
          clickable: kwh > 0,
        };
      });
      const count = bars.filter(d => d.kwh > 0).length;
      const totalKwh = isMonth ? monthKwhTotal : bars.reduce((sum, bar) => sum + bar.kwh, 0);
      const avgDayKwh = count ? totalKwh / count : 0;
      const heroAvgWatts =
        totalRangeActiveSec > 0 && totalRangeActiveKwh > 0
          ? (totalRangeActiveKwh * 3_600_000) / totalRangeActiveSec
          : samples
            ? sumWatts / samples
            : snapshot?.wallWatts ?? 0;
      return {
        chartData: bars,
        chartTitle: isMonth ? billingCycle.fullLabel : '7 ngày qua',
        heroKwh: totalKwh,
        heroVnd: isMonth ? monthCostTotal : kwhToVnd(totalKwh, effectiveRate),
        heroAvgWatts,
        heroSleepSec: totalRangeSleepSec,
        heroSleepKwh: totalRangeSleepKwh,
        avgLineValue: metricMode === 'cost' ? kwhToVnd(avgDayKwh, effectiveRate) : avgDayKwh,
        unitKind: 'kwh' as const,
        activeCatKwh: categories,
      };
    }, [timeframe, isViewingPastDay, drilledDate, drilledRecord, todayRecord, history.recentMinutes, history.days, effectiveRate, curHour, metricMode, snapshot, billingCycle, monthKwhTotal, monthCostTotal, todayKey, settings.billingStartDay]);

  const appRows = useMemo(() => {
    const start = appScope === 'year' ? todayKey.slice(0, 4)
      : appScope === 'month' ? billingCycle.startDateKey : todayKey;
    const buckets = isViewingPastDay ? [drilledRecord?.apps ?? {}]
      : appScope === 'hour' ? [todayRecord?.hours[curHour]?.apps ?? {}]
      : history.days.filter(d => d.date >= start && d.date <= todayKey).map(d => d.apps);
    return aggregateAppUsage(buckets, isViewingPastDay ? [] : snapshot?.apps ?? [], history.appIcons, effectiveRate);
  }, [appScope, todayKey, billingCycle.startDateKey, isViewingPastDay, drilledRecord, todayRecord,
    curHour, history.days, history.appIcons, snapshot?.apps, effectiveRate]);

  const colors = chartColors(metricMode);
  const categories = [
    ['compute', 'CPU & GPU'], ['display', 'Màn hình'],
    ['peripheral', 'Ngoại vi'], ['system', 'Hệ thống'],
  ] as const;
  const hasReadings = chartData.some(bar => bar.kwh > 0 || bar.avgWatts > 0);
  const peak = Math.max(0, ...chartData.map(bar => bar.peakWatts));

  const activePeripheralCount = (snapshot?.components ?? []).filter(
    (c) => c.category === 'peripheral' && c.status !== 'disconnected'
  ).length;

  const liveTodayKwhQuant = Math.round((snapshot?.todayKwh ?? 0) * 1000) / 1000;
  const liveTodayCostQuant = Math.round(snapshot?.todayCostVnd ?? 0);
  const liveTodayActiveMinQuant = Math.floor((snapshot?.todayActiveSec ?? 0) / 60) * 60;
  const liveTodayFallbackWatts =
    todayRecord && todayRecord.samples > 0 ? 0 : Math.round(snapshot?.wallWatts ?? 0);

  const selectedPastFullDate = useMemo(() => {
    if (!isViewingPastDay || !drilledDate) return '';
    const dt = parseLocalDateKey(drilledDate);
    const dd = String(dt.getDate()).padStart(2, '0');
    const mm = String(dt.getMonth() + 1).padStart(2, '0');
    const wd = formatShortDayLabel(drilledDate).weekday;
    return `${wd}, ${dd}/${mm}/${dt.getFullYear()}`;
  }, [isViewingPastDay, drilledDate]);

  const earliestTrackedDateKey = useMemo(
    () =>
      findEarliestRecordedDateKey(
        history.days,
        todayKey,
        (snapshot?.todayKwh ?? 0) > 0.0001 || (snapshot?.todayActiveSec ?? 0) >= 10
      ),
    [history.days, todayKey, snapshot?.todayKwh, snapshot?.todayActiveSec]
  );

  const isSelectedDayBeforeFirstRecord =
    isViewingPastDay &&
    Boolean(drilledDate && earliestTrackedDateKey && drilledDate < earliestTrackedDateKey);

  // Top Summary Strip data (always anchored to Live / Today / Current Cycle — never mutated by past-day drill-down)
  const budgetCfg = settings.budget ?? DEFAULT_BUDGET_SETTINGS;
  const budgetSummary = useMemo(
    () =>
      snapshot?.budget ??
      computeBudgetProgress({
        monthSpentKwh: monthKwhTotal,
        monthSpentVnd: monthCostTotal,
        todaySpentKwh: snapshot?.todayKwh ?? todayRecord?.kwh ?? 0,
        todaySpentVnd: snapshot?.todayCostVnd ?? kwhToVnd(todayRecord?.kwh ?? 0, effectiveRate),
        todayActiveSec: snapshot?.todayActiveSec ?? todayRecord?.activeSec ?? 0,
        settings,
      }),
    [snapshot, monthKwhTotal, monthCostTotal, todayRecord, effectiveRate, settings]
  );

  const todayActiveSecLive = snapshot?.todayActiveSec ?? todayRecord?.activeSec ?? 0;
  const todayBudgetCard = useMemo(
    () => resolveTodayBudgetCardState(budgetSummary, budgetCfg.dailyTimeCapEnabled),
    [budgetSummary, budgetCfg.dailyTimeCapEnabled]
  );
  const budgetEnergyColor =
    todayBudgetCard.energyStatus === 'exceeded'
      ? 'var(--accent-danger)'
      : todayBudgetCard.energyStatus === 'warning'
        ? 'var(--accent-warn)'
        : 'var(--accent-energy)';
  const budgetBadgeColor =
    todayBudgetCard.badgeTone === 'danger'
      ? 'var(--accent-danger)'
      : todayBudgetCard.badgeTone === 'warning'
        ? 'var(--accent-warn)'
        : 'var(--accent-energy)';

  const trackedStartShort = forecast.trackedStartDateKey
    ? `${forecast.trackedStartDateKey.slice(8, 10)}/${forecast.trackedStartDateKey.slice(5, 7)}`
    : null;
  const hasPartialCycleData = forecast.untrackedDaysBeforeStart > 0 && Boolean(trackedStartShort);

  const topLiveApp = useMemo(() => {
    const candidates = (snapshot?.apps ?? []).filter((a) => a.watts >= 0.4);
    if (candidates.length === 0) return null;
    return candidates.reduce((best, cur) => (cur.watts > best.watts ? cur : best), candidates[0]);
  }, [snapshot?.apps]);

  const topLiveShareOfWallPct =
    topLiveApp && (snapshot?.wallWatts ?? 0) > 0
      ? Math.min(100, Math.round((topLiveApp.watts / (snapshot?.wallWatts ?? 1)) * 100))
      : null;

  const pa = settings.powerAutomation ?? DEFAULT_POWER_AUTOMATION;
  const idlePolicy = useMemo(() => normalizeIdlePolicy(pa.idlePolicy, pa), [pa]);
  const liveIdle = snapshot?.automation?.idleStatus ?? null;
  const weeklyKeepAwake = useMemo(
    () => computeWeeklyKeepAwakeMinutes(idlePolicy.schedules),
    [idlePolicy.schedules]
  );
  const idleShortcut = useMemo(() => {
    const pending = liveIdle?.pendingCountdown;
    if (pending) {
      const actionLabel = pending.action === 'shutdown' ? 'tắt máy an toàn' : 'chuyển sang Ngủ';
      return {
        tone: 'warn' as const,
        icon: 'enterprise.warning' as const,
        badge: `Còn ${pending.remainingSec}s`,
        detail: `Chuẩn bị ${actionLabel} · Nhấn để hủy hoặc điều chỉnh`,
      };
    }
    const nowMs = Date.now();
    if (idlePolicy.oneShotUntilMs && idlePolicy.oneShotUntilMs > nowMs) {
      const remSec = Math.max(1, Math.ceil((idlePolicy.oneShotUntilMs - nowMs) / 1000));
      const remText =
        remSec >= 3600
          ? `${String(Math.floor(remSec / 3600)).padStart(2, '0')}:${formatCountdownMmSs(remSec % 3600)}`
          : formatCountdownMmSs(remSec);
      return {
        tone: 'energy' as const,
        icon: 'theme.light' as const,
        badge: `Giữ sáng · ${remText}`,
        detail:
          weeklyKeepAwake.enabledScheduleCount > 0
            ? `Đang bật giữ sáng nhanh · ${weeklyKeepAwake.enabledScheduleCount} lịch TKB · ${formatTimetableDurationVi(weeklyKeepAwake.totalUniqueMinutes)}/tuần`
            : 'Đang bật giữ sáng nhanh · Nhấn để đặt thêm lịch theo TKB tuần',
      };
    }
    if (liveIdle?.stage === 'keeping_awake') {
      const headline = describeIdlePolicyHeadlineVi(liveIdle);
      const blocker = liveIdle.displayBlockers[0]?.labelVi;
      return {
        tone: 'energy' as const,
        icon: 'theme.light' as const,
        badge: 'Đang giữ sáng',
        detail: blocker ? `${headline} · ${blocker}` : headline,
      };
    }
    if (!idlePolicy.enabled) {
      return {
        tone: 'muted' as const,
        icon: 'hw.monitor' as const,
        badge: 'Đang tắt',
        detail:
          weeklyKeepAwake.totalScheduleCount > 0
            ? `${weeklyKeepAwake.totalScheduleCount} lịch giữ sáng đã lưu · Mở để bật và chỉnh TKB`
            : 'Mở nhanh để đặt lịch giữ sáng theo TKB tuần hoặc bật tự động nghỉ',
      };
    }
    const profileSummary = liveIdle
      ? `${liveIdle.activeProfileLabel} · ${liveIdle.derivedTimeline.relativeSummaryVi}`
      : 'Tự động nghỉ đang bật';
    const scheduleSummary =
      weeklyKeepAwake.enabledScheduleCount > 0
        ? `${weeklyKeepAwake.enabledScheduleCount} lịch TKB · ${formatTimetableDurationVi(weeklyKeepAwake.totalUniqueMinutes)}/tuần`
        : 'Chưa đặt lịch giữ sáng';
    return {
      tone: 'cost' as const,
      icon: 'hw.monitor' as const,
      badge: 'Đang bật',
      detail: `${profileSummary} · ${scheduleSummary}`,
    };
  }, [idlePolicy, liveIdle, weeklyKeepAwake]);

  const scrollToForecast = () => {
    document
      .getElementById('overview-forecast-card')
      ?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  };

  return (
    <div className="space-y-4 pb-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 ref={headingRef} tabIndex={-1} className="text-[24px] font-semibold tracking-tight outline-none">Tổng quan</h1>
        <div className="flex flex-wrap items-center gap-2">
          <DayCalendarPicker
            activeDateKey={activeDayKeyForStepper}
            todayKey={todayKey}
            isViewingPastDay={isViewingPastDay}
            days={history.days}
            effectiveRateVndPerKwh={effectiveRate}
            liveTodayKwh={liveTodayKwhQuant}
            liveTodayCostVnd={liveTodayCostQuant}
            isOpen={dayPickerOpen}
            onToggleOpen={handleToggleDayPicker}
            onClose={handleCloseDayPicker}
            onSelectDate={handleSelectDailyDate}
            onStepDay={handleStepDay}
          />
          <div className="relative">
            <Button
              ref={syncTriggerRef}
              variant="subtle"
              size="sm"
              aria-expanded={syncMenuOpen}
              aria-haspopup="menu"
              onClick={() => {
                setDayPickerOpen(false);
                setSyncMenuOpen((v) => !v);
              }}
              disabled={syncingMode !== null}
              title="Nhập lịch sử Windows"
              className="h-[36px] rounded-[11px] px-2.5 text-[12px]"
            >
              <UiIcon
                name="sync"
                size={13}
                weight="bold"
                spin={Boolean(syncingMode)}
                color={syncingMode ? 'var(--accent-energy)' : 'var(--cat-display)'}
              />
              <span>
                {syncingMode === 'srum'
                  ? 'Đang đọc SRUM...'
                  : syncingMode === 'quick'
                    ? 'Đang đồng bộ...'
                    : 'Đồng bộ'}
              </span>
            </Button>

            <Popover
              open={syncMenuOpen}
              anchorRef={syncTriggerRef}
              onClose={(returnFocus) => {
                setSyncMenuOpen(false);
                if (returnFocus) syncTriggerRef.current?.focus({ preventScroll: true });
              }}
              role="menu"
              ariaLabel="Lấy lịch sử trước đó từ Windows"
              align="right"
              offset={8}
              width={308}
              maxWidth={320}
              estimatedWidth={308}
              estimatedHeight={200}
              className="p-2.5 space-y-1.5"
            >
              <div className="px-2 py-1 text-[11px] font-semibold text-[var(--ui-text-muted)]">
                Lấy lịch sử trước đó từ Windows
              </div>
              <button
                type="button"
                role="menuitem"
                onClick={() => syncHistory('quick')}
                className="w-full rounded-[11px] p-2.5 text-left hover:bg-[var(--ui-surface-hover)] transition-colors cursor-pointer"
              >
                <div className="flex items-center justify-between text-[12.5px] font-semibold text-[var(--ui-text)]">
                  <span>Đồng bộ nhanh</span>
                  <span className="rounded-full bg-[var(--accent-cost-soft)] px-1.5 py-0.5 text-[10px] text-[var(--accent-cost)]">
                    Windows
                  </span>
                </div>
                <p className="mt-0.5 text-[11px] text-[var(--ui-text-muted)] leading-snug">
                  Lấy lịch sử bật, tắt máy từ nhật ký Windows trong 30 ngày qua.
                </p>
              </button>

              {!snapshot?.isPackagedStore && (
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => syncHistory('srum')}
                  className="w-full rounded-[11px] p-2.5 text-left hover:bg-[var(--ui-surface-hover)] transition-colors cursor-pointer"
                >
                  <div className="flex items-center justify-between text-[12.5px] font-semibold text-[var(--ui-text)]">
                    <span className="inline-flex items-center gap-1">
                      <UiIcon name="shield" size={14} weight="fill" color="var(--accent-energy)" />
                      Nhập lịch sử ứng dụng
                    </span>
                    <span className="rounded-full bg-[var(--accent-energy-soft)] px-1.5 py-0.5 text-[10px] text-[var(--accent-energy)]">
                      UAC
                    </span>
                  </div>
                  <p className="mt-0.5 text-[11px] text-[var(--ui-text-muted)] leading-snug">
                    Đọc dữ liệu SRUM trong 30 ngày qua. Cần quyền quản trị viên.
                  </p>
                </button>
              )}
            </Popover>
          </div>

        </div>
      </div>

      <NoticeBanner
        visible={Boolean(syncNotice)}
        tone="info"
        onDismiss={() => setSyncNotice(null)}
      >
        {syncNotice}
      </NoticeBanner>

      {/* Top 3-column decision strip: Live / Today / Cycle KPIs immediately visible above the fold */}
      <SurfaceCard padding="none" className="pixel-kpis overflow-hidden">
        <div className="grid grid-cols-1 sm:grid-cols-3 divide-y sm:divide-y-0 sm:divide-x divide-[var(--ui-border)]">
          {/* Column 1: Today's Budget (or Active Time when budget disabled) */}
          <button
            type="button"
            onClick={() => onNavigate('power')}
            className="flex min-w-0 flex-col justify-start gap-2 px-4 py-3.5 min-[1180px]:px-5 min-[1180px]:py-4 text-left hover:bg-[var(--ui-surface-hover)]/50 transition-colors cursor-pointer"
          >
            <div className="flex items-center justify-between gap-2 text-[12px] text-[var(--text-secondary)]">
              <span className="inline-flex items-center gap-1.5 min-w-0">
                <UiIcon
                  name={budgetCfg.enabled ? 'mode.balanced' : 'metric.time'}
                  size={14}
                  weight="duotone"
                  color={budgetCfg.enabled ? budgetEnergyColor : 'var(--accent-energy)'}
                />
                <span className="truncate font-medium">
                  {budgetCfg.enabled ? 'Hạn mức hôm nay' : 'Thời gian hoạt động hôm nay'}
                </span>
              </span>
              {budgetCfg.enabled && todayBudgetCard.badgeLabel && (
                <span
                  className="shrink-0 rounded-full px-1.5 py-0.5 text-[10px] font-semibold"
                  style={{
                    color: budgetBadgeColor,
                    backgroundColor:
                      todayBudgetCard.badgeTone === 'danger'
                        ? 'var(--danger-soft)'
                        : 'var(--accent-warn-soft)',
                  }}
                >
                  {todayBudgetCard.badgeLabel}
                </span>
              )}
            </div>

            {budgetCfg.enabled ? (
              <div className="space-y-2">
                <div className="flex flex-wrap items-baseline justify-between gap-x-2 gap-y-0.5">
                  <AnimatedNumber
                    value={Math.round(budgetSummary.todayPct)}
                    formatter={(v) => `${Math.round(v)}%`}
                    className="font-mono-num text-[24px] min-[1180px]:text-[26px] font-bold tracking-tight leading-none"
                    style={{
                      color:
                        todayBudgetCard.energyStatus === 'safe'
                          ? 'var(--text-primary)'
                          : budgetEnergyColor,
                    }}
                  />
                  <span className="font-mono-num text-[11.5px] min-[1180px]:text-[12px] text-[var(--text-secondary)] whitespace-nowrap">
                    {formatVnd(budgetSummary.todaySpentVnd)} / {formatVnd(budgetSummary.dailyCapVnd)}
                  </span>
                </div>
                <ProgressBar className="pixel-meter" value={budgetSummary.todayPct} color={budgetEnergyColor} size="sm" />
                {todayBudgetCard.secondaryNote && (
                  <div
                    className="text-[11px] font-mono-num truncate"
                    style={{ color: budgetBadgeColor }}
                  >
                    {todayBudgetCard.secondaryNote}
                  </div>
                )}
              </div>
            ) : (
              <div>
                <div className="font-mono-num text-[24px] min-[1180px]:text-[26px] font-bold tracking-tight leading-none text-[var(--text-primary)]">
                  {formatDurationVi(todayActiveSecLive)}
                </div>
                <div className="mt-1.5 text-[12px] text-[var(--text-secondary)] truncate">
                  Hôm nay · Chưa bật hạn mức
                </div>
              </div>
            )}
          </button>

          {/* Column 2: End-of-cycle Forecast */}
          <button
            type="button"
            onClick={scrollToForecast}
            className="flex min-w-0 flex-col justify-start gap-2 px-4 py-3.5 min-[1180px]:px-5 min-[1180px]:py-4 text-left hover:bg-[var(--ui-surface-hover)]/50 transition-colors cursor-pointer"
          >
            <div className="flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)]">
              <UiIcon name="trend.up" size={14} weight="bold" color="var(--accent-cost)" />
              <span className="truncate font-medium">Dự báo cuối kỳ</span>
            </div>
            <div>
              <AnimatedNumber
                value={forecast.projectedMonthlyBill.totalVnd}
                formatter={(v) => formatVnd(v)}
                className="font-mono-num text-[24px] min-[1180px]:text-[26px] font-bold tracking-tight leading-none text-[var(--accent-cost)]"
              />
              <div className="mt-1.5 flex items-center gap-x-1.5 text-[12px] text-[var(--text-secondary)] truncate">
                <span className="whitespace-nowrap">
                  {forecast.daysRemaining > 0 ? `Còn ${forecast.daysRemaining} ngày` : 'Ngày cuối kỳ'}
                </span>
                <span>·</span>
                <span className="font-mono-num font-medium text-[var(--accent-energy)] whitespace-nowrap">
                  {formatKwh(forecast.projectedMonthlyKwh)}
                </span>
                {hasPartialCycleData && (
                  <>
                    <span className="hidden min-[1180px]:inline">·</span>
                    <span className="hidden min-[1180px]:inline whitespace-nowrap">Đo từ {trackedStartShort}</span>
                  </>
                )}
              </div>
            </div>
          </button>

          {/* Column 3: Highest power app right now */}
          <button
            type="button"
            onClick={() => onNavigate('apps')}
            className="flex min-w-0 flex-col justify-start gap-2 px-4 py-3.5 min-[1180px]:px-5 min-[1180px]:py-4 text-left hover:bg-[var(--ui-surface-hover)]/50 transition-colors cursor-pointer"
          >
            <div className="flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)]">
              <UiIcon name="nav.apps" size={14} weight="duotone" color="var(--cat-system)" />
              <span className="truncate font-medium">Dùng nhiều điện nhất lúc này</span>
            </div>
            {topLiveApp ? (
              <div className="min-w-0">
                <div
                  className="truncate text-[22px] min-[1180px]:text-[24px] font-semibold tracking-tight leading-none text-[var(--text-primary)]"
                  title={topLiveApp.name}
                >
                  {topLiveApp.name}
                </div>
                <div className="mt-1.5 flex items-center gap-x-1.5 text-[12px] text-[var(--text-secondary)] font-mono-num truncate">
                  <span className="font-semibold text-[var(--accent-energy)] whitespace-nowrap">
                    {formatWatts(topLiveApp.watts, 1)}
                  </span>
                  {topLiveShareOfWallPct !== null && (
                    <>
                      <span>·</span>
                      <span className="truncate">{topLiveShareOfWallPct}% tổng công suất</span>
                    </>
                  )}
                </div>
              </div>
            ) : (
              <div>
                <div className="text-[18px] font-semibold tracking-tight leading-none text-[var(--text-secondary)]">
                  Đang chờ dữ liệu
                </div>
                <div className="mt-1.5 text-[12px] text-[var(--text-tertiary)] truncate">
                  Theo dõi tiến trình đang chạy
                </div>
              </div>
            )}
          </button>
        </div>
      </SurfaceCard>

      {/* Compact, high-visibility Keep-Awake & Auto-Idle shortcut into Tiết kiệm */}
      <SurfaceCard
        padding="none"
        className={`px-4 py-2.5 min-[1180px]:px-5 transition-colors ${
          idleShortcut.tone === 'warn'
            ? 'border-[var(--accent-warn)]! bg-[var(--accent-warn-soft)]/50'
            : ''
        }`}
      >
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <button
            type="button"
            onClick={() => onNavigate('power', { powerFocus: 'keep-awake-schedule' })}
            className="flex min-w-0 flex-1 items-center gap-3 rounded-[8px] py-0.5 text-left transition-opacity hover:opacity-90 cursor-pointer"
          >
            <span
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px]"
              style={{
                backgroundColor:
                  idleShortcut.tone === 'warn'
                    ? 'var(--accent-warn-soft)'
                    : idleShortcut.tone === 'energy'
                      ? 'var(--accent-energy-soft)'
                      : idleShortcut.tone === 'cost'
                        ? 'var(--accent-cost-soft)'
                        : 'var(--bg-elevated)',
              }}
            >
              <UiIcon
                name={idleShortcut.icon}
                size={16}
                weight="duotone"
                color={
                  idleShortcut.tone === 'warn'
                    ? 'var(--accent-warn)'
                    : idleShortcut.tone === 'energy'
                      ? 'var(--accent-energy)'
                      : idleShortcut.tone === 'cost'
                        ? 'var(--accent-cost)'
                        : 'var(--text-secondary)'
                }
              />
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[13px] font-semibold text-[var(--text-primary)]">
                  Giữ sáng &amp; tự động nghỉ
                </span>
                <span
                  className="inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-semibold font-mono-num"
                  style={{
                    color:
                      idleShortcut.tone === 'warn'
                        ? 'var(--accent-warn)'
                        : idleShortcut.tone === 'energy'
                          ? 'var(--accent-energy)'
                          : idleShortcut.tone === 'cost'
                            ? 'var(--accent-cost)'
                            : 'var(--text-secondary)',
                    backgroundColor:
                      idleShortcut.tone === 'warn'
                        ? 'var(--accent-warn-soft)'
                        : idleShortcut.tone === 'energy'
                          ? 'var(--accent-energy-soft)'
                          : idleShortcut.tone === 'cost'
                            ? 'var(--accent-cost-soft)'
                            : 'var(--bg-elevated)',
                  }}
                >
                  {idleShortcut.badge}
                </span>
              </div>
              <p className="truncate text-[12px] text-[var(--text-secondary)]">
                {idleShortcut.detail}
              </p>
            </div>
          </button>

          <div className="flex flex-wrap items-center gap-1.5">
            <Button
              variant="subtle"
              size="sm"
              leadingIcon="timeframe.daily"
              trailingIcon="arrow.right"
              onClick={() => onNavigate('power', { powerFocus: 'keep-awake-schedule' })}
            >
              Đặt lịch giữ sáng
            </Button>
            <Button
              variant="ghost"
              size="sm"
              leadingIcon="sliders"
              onClick={() => onNavigate('power', { powerFocus: 'idle-profile' })}
            >
              Tự động nghỉ
            </Button>
          </div>
        </div>
      </SurfaceCard>

      <SurfaceCard padding="none" className="p-5 min-[1180px]:px-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          {isViewingPastDay ? (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="subtle"
                size="sm"
                leadingIcon="arrow.left"
                onClick={() => setDrilledDate(null)}
              >
                Về {timeframe === 'month' ? billingCycle.shortLabel : timeframe === 'daily' ? '7 ngày qua' :
                  timeframe === 'hourly' ? '60 phút qua' : 'Hôm nay'}
              </Button>
              <span className="rounded-full bg-[var(--accent-energy-soft)] px-2.5 py-1 text-[11.5px] font-semibold text-[var(--accent-energy)]">
                Lịch sử · {selectedPastFullDate}
              </span>
            </div>
          ) : (
          <SegmentedControl<TimeframeMode>
            id="timeframe-tabs"
            size="sm"
            value={timeframe}
            onChange={(val) => {
              setDayPickerOpen(false);
              setDrilledDate(null);
              setSelectedHour(null);
              setTimeframe(val);
            }}
            options={[
              { value: 'today', label: 'Hôm nay', icon: 'timeframe.today' },
              { value: 'hourly', label: '60 phút', icon: 'timeframe.hourly' },
              { value: 'daily', label: '7 ngày', icon: 'timeframe.daily' },
              { value: 'month', label: settings.billingStartDay > 1 ? 'Kỳ này' : 'Tháng này', icon: 'timeframe.month' },
            ]}
          />
          )}
          <SegmentedControl<MetricMode>
            id="metric-mode-switch"
            size="sm"
            value={metricMode}
            onChange={onMetricModeChange}
            options={[
              {
                value: 'energy',
                label: 'Điện năng',
                icon: 'metric.energy',
                accentColor: 'var(--accent-energy)',
              },
              {
                value: 'cost',
                label: 'Tiền điện',
                icon: 'metric.cost',
                accentColor: 'var(--accent-cost)',
              },
            ]}
          />
        </div>
        <div className="my-5 flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-xs font-medium text-[var(--text-secondary)]">
              {metricMode === 'cost' ? 'Tiền điện ước tính' : 'Điện tiêu thụ'} · {chartTitle}
            </h2>
            <div className="mt-1 flex flex-wrap items-baseline gap-3">
              {hasReadings || heroKwh > 0 ? <>
                <AnimatedNumber
                  key={metricMode}
                  value={metricMode === 'cost' ? heroVnd : heroKwh}
                  formatter={metricMode === 'cost' ? formatVnd : formatKwh}
                  className={`text-[32px] font-semibold tracking-tight leading-tight ${
                    metricMode === 'cost' ? 'text-[var(--accent-cost)]' : 'text-[var(--text-primary)]'
                  }`}
                />
                <span
                  className={`text-sm font-semibold font-mono-num ${
                    metricMode === 'cost' ? 'text-[var(--accent-energy)]' : 'text-[var(--accent-cost)]'
                  }`}
                >
                  ≈ {metricMode === 'cost' ? formatKwh(heroKwh, true) : formatVnd(heroVnd)}
                </span>
              </> : (
                <span className="font-semibold text-xl">
                  {isSelectedDayBeforeFirstRecord ? 'Máy tính chưa xuất hiện' : 'Chưa có dữ liệu'}
                </span>
              )}
            </div>
          </div>
          {hasReadings && (
            <dl className="flex gap-6 text-right">
              <div>
                <dt className="text-xs text-[var(--text-secondary)]">
                  {heroSleepSec >= 60 || heroSleepKwh > 0.0001
                    ? 'TB khi bật'
                    : 'Công suất trung bình'}
                </dt>
                <dd className="mt-1 text-lg font-semibold font-mono-num">{formatWatts(heroAvgWatts)}</dd>
              </div>
              {peak > 0 && <div className="pl-6 border-l border-[var(--border-hairline)]">
                <dt className="text-xs text-[var(--text-secondary)]">{!isViewingPastDay && timeframe === 'hourly' ? 'Đỉnh theo phút' : 'Cao nhất'}</dt>
                <dd className="mt-1 text-lg font-semibold font-mono-num">{formatWatts(peak)}</dd>
              </div>}
            </dl>
          )}
        </div>
        {hasReadings ? (
            <ScreenTimeChart
              key={`${timeframe}-${drilledDate}`}
              data={chartData}
              metricMode={metricMode}
              viewKey={`${timeframe}-${drilledDate ?? 'root'}`}
              averageValue={avgLineValue}
              unitKind={unitKind}
              selectedBarKey={activeHour === null ? drilledDate : `h-${activeHour}`}
              onBarClick={showChartDay}
              onEscape={activeHour === null ? undefined : () => setSelectedHour(null)}
            />
        ) : (
          <div className="h-48 rounded-lg bg-[var(--bg-subtle)] flex flex-col items-center justify-center gap-3 text-sm text-[var(--text-secondary)]">
            <UiIcon name="timeframe.daily" size={28} weight="duotone" />
            {isViewingPastDay
              ? isSelectedDayBeforeFirstRecord
                ? `Máy tính chưa xuất hiện vào ${selectedPastFullDate}.`
                : `Chưa có dữ liệu ngày ${selectedPastFullDate}.`
              : snapshot
                ? 'Chưa có số liệu trong khoảng thời gian này.'
                : 'Đang chờ dữ liệu từ cảm biến.'}
            {isViewingPastDay && (
              <Button variant="secondary" size="sm" onClick={() => handleSelectDailyDate(todayKey)}>
                Về hôm nay
              </Button>
            )}
          </div>
        )}
        {activeHour !== null && (
          <HourActivityDetail key={`${todayKey}-${activeHour}`} dateKey={todayKey} hour={activeHour}
            currentMinute={activeHour === curHour ? now.getMinutes() : null}
            minutes={history.recentMinutes} onClose={closeHourDetail} />
        )}
        {showHourPicker && (
          <label className="mt-3 flex flex-wrap items-center gap-2 text-xs text-[var(--text-secondary)]">
            Chọn giờ để xem chi tiết
            <select ref={hourPickerRef} value={activeHour ?? ''}
              onChange={(event) => { if (event.target.value !== '') setSelectedHour({ date: todayKey, hour: Number(event.target.value) }); }}
              onKeyDown={(event) => { if (event.key === 'Escape') setSelectedHour(null); }}
              className="min-h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-3 text-sm text-[var(--text-primary)]">
              <option value="" disabled>Chọn giờ</option>
              {chartData.slice(0, curHour + 1).map((bar, hour) => <option key={bar.key} value={hour}>{bar.fullTitle}</option>)}
            </select>
          </label>
        )}
        {hasReadings && (
          <>
            <div className="mt-3 pt-3 border-t border-[var(--border-hairline)] grid grid-cols-2 sm:grid-cols-4 gap-2">
              {(() => {
                const rawCostParts = categories.map(([key]) =>
                  kwhToVnd(activeCatKwh[key], effectiveRate)
                );
                const exactCostParts =
                  metricMode === 'cost' && heroVnd >= 10
                    ? allocateLargestRemainder(rawCostParts, Math.round(heroVnd))
                    : null;
                return categories.map(([key, label], idx) => (
                  <button key={key} type="button" title="Xem phần cứng" onClick={() => onNavigate('hardware')}
                    className="flex flex-wrap items-center justify-center gap-x-2 gap-y-1 px-1.5 py-2 rounded-lg hover:bg-[var(--bg-hover)] text-xs text-[var(--text-secondary)] cursor-pointer">
                    <span className="size-2.5 shrink-0 rounded-[3px]" style={{background: colors[key]}} />
                    {label}
                    <strong className="font-semibold text-[var(--text-primary)] font-mono-num">
                      {metricMode === 'cost'
                        ? formatVnd(exactCostParts ? exactCostParts[idx] : rawCostParts[idx])
                        : formatKwh(activeCatKwh[key], true)}
                    </strong>
                  </button>
                ));
              })()}
            </div>
            {(heroSleepSec >= 60 || heroSleepKwh > 0.0001) && (
              <div className="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)]/55 px-3 py-2 text-xs text-[var(--text-secondary)]">
                <span className="inline-flex items-center gap-1.5">
                  <UiIcon name="theme.dark" size={13} weight="duotone" color="var(--cat-system)" />
                  <span>
                    Trong đó chế độ ngủ (Standby):{' '}
                    <strong className="font-mono-num text-[var(--text-primary)]">
                      {formatDurationVi(heroSleepSec)}
                    </strong>
                  </span>
                </span>
                <span className="font-mono-num font-semibold text-[var(--text-primary)]">
                  {metricMode === 'cost'
                    ? `${formatVnd(kwhToVnd(heroSleepKwh, effectiveRate))} · ${formatKwh(heroSleepKwh, true)}`
                    : `${formatKwh(heroSleepKwh, true)} · ${formatVnd(kwhToVnd(heroSleepKwh, effectiveRate))}`}
                </span>
              </div>
            )}
          </>
        )}
      </SurfaceCard>

      <DailyHistoryCard
        days={history.days}
        todayKey={todayKey}
        selectedDateKey={isViewingPastDay ? drilledDate : null}
        effectiveRateVndPerKwh={effectiveRate}
        metricMode={metricMode}
        liveTodayKwh={liveTodayKwhQuant}
        liveTodayCostVnd={liveTodayCostQuant}
        liveTodayActiveSec={liveTodayActiveMinQuant}
        liveTodayFallbackWatts={liveTodayFallbackWatts}
        onSelectDate={showHistoryDay}
      />

      <div className="grid grid-cols-1 min-[1160px]:grid-cols-12 gap-4 items-start">
        <div className="min-[1160px]:col-span-7 space-y-5">

          <LiveRunningAppsCard
            apps={snapshot?.apps ?? []}
            appIcons={history.appIcons}
            effectiveRateVndPerKwh={effectiveRate}
            metricMode={metricMode}
            compact
            onViewAll={() => onNavigate('apps')}
          />

          <AppUsageList
            apps={appRows}
            metricMode={metricMode}
            sortMode={appSort}
            onSortChange={setAppSort}
            title={
              isViewingPastDay && drilledDate
                ? `Ứng dụng ngày ${formatShortDayLabel(drilledDate).weekday}, ${formatShortDayLabel(drilledDate).dayMonth}`
                : 'Mức sử dụng theo ứng dụng'
            }
            emptyMessage={
              isViewingPastDay && !hasSelectedDayData
                ? 'Chưa có dữ liệu ứng dụng'
                : undefined
            }
            headerExtra={
              !isViewingPastDay ? (
                <SegmentedControl<OverviewAppScope>
                  id="overview-app-scope"
                  size="sm"
                  value={appScope}
                  onChange={setAppScope}
                  options={[
                    { value: 'hour', label: 'Giờ này' },
                    { value: 'today', label: 'Hôm nay' },
                    { value: 'month', label: settings.billingStartDay > 1 ? 'Kỳ này' : 'Tháng này' },
                    { value: 'year', label: 'Năm nay' },
                  ]}
                />
              ) : undefined
            }
            maxItems={8}
            onViewAll={() => onNavigate('apps')}
          />
        </div>

        <div className="min-[1160px]:col-span-5 space-y-4">
          {(snapshot || history.days.length > 0) && <ForecastCard
            id="overview-forecast-card"
            forecast={forecast}
            settings={settings}
            billingCycle={billingCycle}
            monthKwh={monthKwhTotal}
            monthCostVnd={monthCostTotal}
            todayActiveSec={snapshot?.todayActiveSec ?? todayRecord?.activeSec ?? 0}
            peakWattsToday={Math.max(todayRecord?.peakWatts ?? 0, snapshot?.wallWatts ?? 0)}
            onUpdateSettings={onUpdateSettings}
          />}

          <SavingsComparisonCard
            snapshot={snapshot}
            history={history}
            compact
            onOpenDetails={() => onNavigate('power')}
          />

          <button
            type="button"
            onClick={() => onNavigate('hardware')}
            className="w-full rounded-[var(--ui-radius-card)] border border-[var(--ui-border)] bg-[var(--ui-surface)] shadow-[var(--ui-shadow-card)] p-4 flex items-center justify-between text-left hover:border-[var(--ui-border-strong)] transition-colors cursor-pointer"
          >
            <div>
              <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                Linh kiện và thiết bị
              </div>
              <div className="text-[12px] text-[var(--text-secondary)] mt-0.5">
                {snapshot?.cpuSensorReal ? 'Cảm biến CPU' : 'CPU ước tính'} ·{' '}
                {snapshot?.gpuSensorReal ? 'Cảm biến GPU' : 'GPU ước tính'} ·{' '}
                {activePeripheralCount} ngoại vi hoạt động
              </div>
            </div>
            <span className="text-[12.5px] font-semibold text-[var(--accent-energy)] shrink-0 pl-3">
              Chi tiết →
            </span>
          </button>
        </div>
      </div>
    </div>
  );
}
