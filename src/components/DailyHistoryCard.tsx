import { memo, useMemo, useState } from 'react';
import type { DayRecord } from '../types/telemetry';
import type { MetricMode } from './ScreenTimeChart';
import { ProgressBar, SegmentedControl, SurfaceCard, UiIcon } from '../ui';
import {
  buildCalendarWeekSummary,
  buildPreviousDaysList,
  getEmptyDayStatusLabel,
  getMinWeekOffset,
  type DailySummaryItem,
} from '../lib/dailyHistory';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';

type DailyHistoryTab = 'week' | 'past';

interface DailyHistoryCardProps {
  days: DayRecord[];
  todayKey: string;
  selectedDateKey: string | null;
  effectiveRateVndPerKwh: number;
  metricMode: MetricMode;
  liveTodayKwh: number;
  liveTodayCostVnd: number;
  liveTodayActiveSec: number;
  liveTodayFallbackWatts: number;
  onSelectDate: (dateKey: string) => void;
}

export const DailyHistoryCard = memo(function DailyHistoryCard({
  days,
  todayKey,
  selectedDateKey,
  effectiveRateVndPerKwh,
  metricMode,
  liveTodayKwh,
  liveTodayCostVnd,
  liveTodayActiveSec,
  liveTodayFallbackWatts,
  onSelectDate,
}: DailyHistoryCardProps) {
  const [viewMode, setViewMode] = useState<DailyHistoryTab>('week');
  const [weekOffset, setWeekOffset] = useState(0);

  const minWeekOffset = useMemo(() => getMinWeekOffset(days, todayKey), [days, todayKey]);
  const clampedWeekOffset = Math.max(minWeekOffset, Math.min(0, weekOffset));

  const weekSummary = useMemo(
    () =>
      buildCalendarWeekSummary({
        days,
        todayKey,
        weekOffset: clampedWeekOffset,
        effectiveRateVndPerKwh,
        liveTodayKwh,
        liveTodayCostVnd,
        liveTodayActiveSec,
        liveWallWatts: liveTodayFallbackWatts,
      }),
    [
      days,
      todayKey,
      clampedWeekOffset,
      effectiveRateVndPerKwh,
      liveTodayKwh,
      liveTodayCostVnd,
      liveTodayActiveSec,
      liveTodayFallbackWatts,
    ]
  );

  const previousDays = useMemo(
    () =>
      buildPreviousDaysList({
        days,
        todayKey,
        effectiveRateVndPerKwh,
      }),
    [days, todayKey, effectiveRateVndPerKwh]
  );

  const pastStats = useMemo(() => {
    const withData = previousDays.filter((d) => d.hasData);
    const totalKwh = withData.reduce((acc, d) => acc + d.kwh, 0);
    const totalCostVnd = withData.reduce((acc, d) => acc + d.costVnd, 0);
    const avgKwh = withData.length > 0 ? totalKwh / withData.length : 0;
    const avgCostVnd = withData.length > 0 ? totalCostVnd / withData.length : 0;
    const peakDay =
      withData.length > 0
        ? withData.reduce((best, cur) => (cur.kwh > best.kwh ? cur : best), withData[0])
        : null;
    const yesterday = previousDays.find((d) => d.isYesterday) ?? null;
    return {
      count: withData.length,
      totalKwh,
      totalCostVnd,
      avgKwh,
      avgCostVnd,
      peakDay,
      yesterday,
    };
  }, [previousDays]);

  const rows: DailySummaryItem[] = viewMode === 'week' ? weekSummary.days : previousDays;
  const shareDenominator = useMemo(() => {
    const total = rows.reduce(
      (acc, d) => acc + (metricMode === 'cost' ? d.costVnd : d.kwh),
      0
    );
    return Math.max(1e-6, total);
  }, [rows, metricMode]);

  const accentColor = metricMode === 'cost' ? 'var(--accent-cost)' : 'var(--accent-energy)';
  const activeSelectionKey = selectedDateKey ?? todayKey;

  return (
    <SurfaceCard padding="md" className="space-y-3.5">
      {/* Header Row: Title + Segmented Switch (Từng ngày trong tuần | Các ngày trước) */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <UiIcon name="timeframe.daily" size={17} weight="duotone" color="var(--accent-energy)" />
            <h3 className="text-[15px] font-semibold tracking-tight text-[var(--text-primary)]">
              Tiêu thụ theo ngày
            </h3>
          </div>
          <p className="text-[12px] text-[var(--text-secondary)] mt-0.5">
            Chọn một ngày để xem biểu đồ theo giờ.
          </p>
        </div>

        <SegmentedControl<DailyHistoryTab>
          id="daily-history-mode"
          size="sm"
          value={viewMode}
          onChange={setViewMode}
          options={[
            {
              value: 'week',
              label: 'Theo tuần',
              icon: 'timeframe.daily',
            },
            {
              value: 'past',
              label: `Trước hôm nay (${pastStats.count})`,
              icon: 'history',
            },
          ]}
        />
      </div>

      {/* Sub-bar: Week Navigation & Week Totals OR Yesterday + Past Summary */}
      {viewMode === 'week' ? (
        <div className="rounded-[10px] bg-[var(--bg-subtle)]/50 px-3 py-2 flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              disabled={clampedWeekOffset <= minWeekOffset}
              onClick={() => setWeekOffset(clampedWeekOffset - 1)}
              title="Xem tuần trước"
              className="h-7 w-7 rounded-[8px] border border-[var(--border-hairline)] bg-[var(--bg-elevated)] flex items-center justify-center text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
            >
              <UiIcon name="caret.left" size={14} weight="bold" />
            </button>
            <div className="px-2 text-[12.5px] font-semibold text-[var(--text-primary)] whitespace-nowrap">
              {weekSummary.title}{' '}
              <span className="font-mono-num font-normal text-[var(--text-secondary)]">
                ({weekSummary.rangeLabel})
              </span>
            </div>
            <button
              type="button"
              disabled={clampedWeekOffset >= 0}
              onClick={() => setWeekOffset(clampedWeekOffset + 1)}
              title="Xem tuần sau"
              className="h-7 w-7 rounded-[8px] border border-[var(--border-hairline)] bg-[var(--bg-elevated)] flex items-center justify-center text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
            >
              <UiIcon name="caret.right" size={14} weight="bold" />
            </button>
            {clampedWeekOffset < 0 && (
              <button
                type="button"
                onClick={() => setWeekOffset(0)}
                className="ml-1 rounded-[8px] border border-[#0A84FF]/35 bg-[#0A84FF]/12 px-2 py-1 text-[11px] font-semibold text-[var(--accent-energy)] hover:bg-[#0A84FF]/20 cursor-pointer whitespace-nowrap"
              >
                Về tuần này
              </button>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-3 font-mono-num text-[12px]">
            <span className="text-[var(--text-secondary)]">
              Tổng tuần:{' '}
              <strong className="text-[var(--cat-display)]">{formatKwh(weekSummary.totalKwh)}</strong>
              {' · '}
              <strong className="text-[var(--accent-cost)]">{formatVnd(weekSummary.totalCostVnd)}</strong>
            </span>
            {weekSummary.activeDaysCount > 0 && (
              <span className="text-[var(--text-tertiary)] hidden sm:inline">
                TB/ngày ({weekSummary.activeDaysCount} ngày):{' '}
                <strong className="text-[var(--text-primary)]">
                  {formatKwh(weekSummary.avgDayKwh)}
                </strong>{' '}
                ({formatVnd(weekSummary.avgDayCostVnd)})
              </span>
            )}
          </div>
        </div>
      ) : (
        <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
          <button
            type="button"
            onClick={() => pastStats.yesterday && onSelectDate(pastStats.yesterday.date)}
            className="rounded-[13px] border border-[#0A84FF]/30 bg-[#0A84FF]/8 px-3.5 py-2.5 text-left hover:bg-[#0A84FF]/14 cursor-pointer"
          >
            <div className="text-[11px] font-medium text-[var(--text-secondary)]">
              Hôm qua ({pastStats.yesterday?.weekdayShort} {pastStats.yesterday?.dayMonth})
            </div>
            <div className="mt-0.5 flex flex-wrap items-baseline gap-x-2 font-mono-num">
              <span className="text-[15px] font-bold text-[var(--accent-cost)]">
                {pastStats.yesterday?.hasData ? formatVnd(pastStats.yesterday.costVnd) : 'Chưa có dữ liệu'}
              </span>
              <span className="text-[12px] font-semibold text-[var(--cat-display)]">
                {pastStats.yesterday?.hasData && formatKwh(pastStats.yesterday.kwh, true)}
              </span>
            </div>
          </button>

          <div className="rounded-[13px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/45 px-3.5 py-2.5">
            <div className="text-[11px] font-medium text-[var(--text-secondary)]">
              Trung bình ({pastStats.count} ngày)
            </div>
            <div className="mt-0.5 flex flex-wrap items-baseline gap-x-2 font-mono-num">
              <span className="text-[15px] font-bold text-[var(--text-primary)]">
                {pastStats.count ? formatVnd(pastStats.avgCostVnd) : 'Chưa có dữ liệu'}
              </span>
              <span className="text-[12px] font-semibold text-[var(--cat-display)]">
                {pastStats.count > 0 && formatKwh(pastStats.avgKwh, true)}
              </span>
            </div>
          </div>

          <button
            type="button"
            disabled={!pastStats.peakDay}
            onClick={() => pastStats.peakDay && onSelectDate(pastStats.peakDay.date)}
            className="rounded-[13px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/45 px-3.5 py-2.5 text-left hover:bg-[var(--bg-hover)] disabled:opacity-50 cursor-pointer"
          >
            <div className="flex items-center gap-1 text-[11px] font-medium text-[var(--text-secondary)]">
              <UiIcon name="fire" size={12} weight="fill" color="var(--cat-peripheral)" />
              <span>
                Ngày cao nhất
                {pastStats.peakDay
                  ? ` (${pastStats.peakDay.weekdayShort} ${pastStats.peakDay.dayMonth})`
                  : ''}
              </span>
            </div>
            <div className="mt-0.5 flex flex-wrap items-baseline gap-x-2 font-mono-num">
              <span className="text-[15px] font-bold text-[var(--cat-peripheral)]">
                {pastStats.peakDay ? formatVnd(pastStats.peakDay.costVnd) : '—'}
              </span>
              <span className="text-[12px] font-semibold text-[var(--text-secondary)]">
                {pastStats.peakDay ? formatKwh(pastStats.peakDay.kwh, true) : ''}
              </span>
            </div>
          </button>
        </div>
      )}

      {/* Daily Rows List */}
      <div
        className={`${
          viewMode === 'past' ? 'max-h-[348px] overflow-y-auto ios-scroll pr-1' : ''
        } divide-y divide-[var(--border-hairline)]`}
      >
        {rows.map((day) => {
          const isSelected = activeSelectionKey === day.date;
          const val = metricMode === 'cost' ? day.costVnd : day.kwh;
          // True proportion of total period (20% fills exactly 20% of track width)
          const exactSharePct =
            day.hasData && shareDenominator > 0
              ? Math.max(0, Math.min(100, (val / shareDenominator) * 100))
              : 0;
          const shareLabel =
            !day.hasData
              ? '–'
              : exactSharePct > 0 && exactSharePct < 1
                ? '<1%'
                : `${Math.round(exactSharePct)}%`;

          return (
            <button
              key={day.date}
              type="button"
              disabled={day.isFuture}
              aria-pressed={isSelected}
              onClick={() => !day.isFuture && onSelectDate(day.date)}
              className={`w-full flex items-center gap-3 px-2.5 py-2.5 text-left rounded-[11px] transition-colors ${
                day.isFuture
                  ? 'opacity-45 cursor-default'
                  : isSelected
                    ? 'bg-[var(--accent-energy-soft)] cursor-pointer'
                    : 'hover:bg-[var(--bg-hover)] cursor-pointer'
              }`}
            >
              {/* Weekday Badge + Date */}
              <div className="flex items-center gap-2.5 w-[205px] shrink-0">
                <span
                  className={`h-8 w-9 rounded-[9px] flex items-center justify-center font-mono-num text-[12px] font-bold shrink-0 ${
                    day.isToday
                      ? 'bg-[#30D158]/20 text-[var(--accent-cost)]'
                      : day.isYesterday
                        ? 'bg-[#0A84FF]/18 text-[var(--accent-energy)]'
                        : isSelected
                          ? 'bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]'
                          : 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]'
                  }`}
                >
                  {day.weekdayShort}
                </span>
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5">
                    <span className="font-mono-num text-[13px] font-semibold text-[var(--text-primary)] whitespace-nowrap">
                      {viewMode === 'past' ? day.fullDateLabel : day.dayMonth}
                    </span>
                    {day.relativeBadge && (
                      <span
                        className={`rounded-full px-1.5 py-0.5 text-[10px] font-semibold whitespace-nowrap ${
                          day.isToday
                            ? 'bg-[#30D158]/16 text-[var(--accent-cost)]'
                            : 'bg-[#0A84FF]/16 text-[var(--accent-energy)]'
                        }`}
                      >
                        {day.relativeBadge}
                      </span>
                    )}
                  </div>
                  <div className="text-[11px] text-[var(--text-tertiary)] truncate">
                    {day.hasData
                      ? day.activeSec > 0
                        ? `${formatDurationVi(day.activeSec)}${day.sleepSec >= 60 ? ` · Ngủ ${formatDurationVi(day.sleepSec)}` : ''} · TB ${formatWatts(day.avgWatts, 0)}`
                        : `Ngủ ${formatDurationVi(day.sleepSec)}`
                      : getEmptyDayStatusLabel(day)}
                  </div>
                </div>
              </div>

              {/* True-Proportion Bar + Share % */}
              <div className="flex-1 min-w-[80px] flex items-center gap-2.5">
                <ProgressBar
                  value={exactSharePct}
                  color={accentColor}
                  size="sm"
                  opacity={isSelected ? 1 : 0.72}
                  className="flex-1"
                />
                <span className="font-mono-num text-[11px] text-[var(--text-tertiary)] w-8 text-right shrink-0">
                  {shareLabel}
                </span>
              </div>

              {/* Both kWh and VND Always Visible Side-by-Side / Stacked Cleanly */}
              <div className="w-[152px] sm:w-[186px] shrink-0 flex items-baseline justify-end gap-2.5 font-mono-num text-right">
                <span
                  className={`text-[12.5px] whitespace-nowrap ${
                    metricMode === 'energy'
                      ? 'font-bold text-[var(--cat-display)]'
                      : 'font-medium text-[var(--text-secondary)]'
                  }`}
                >
                  {day.hasData ? formatKwh(day.kwh, true) : '–'}
                </span>
                <span className="text-[var(--border-strong)] text-[11px]">·</span>
                <span
                  className={`text-[13px] min-w-[68px] whitespace-nowrap ${
                    metricMode === 'cost'
                      ? 'font-bold text-[var(--accent-cost)]'
                      : 'font-medium text-[var(--text-secondary)]'
                  }`}
                >
                  {day.hasData ? formatVnd(day.costVnd) : '–'}
                </span>
              </div>
            </button>
          );
        })}
      </div>
    </SurfaceCard>
  );
});
