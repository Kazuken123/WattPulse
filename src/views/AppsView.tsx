import { useCallback, useMemo, useRef, useState } from 'react';
import type { AppSettings, HistoryPayload, LiveSnapshot } from '../types/telemetry';
import {
  calculatePcElectricityCost,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
} from '../lib/tariff';
import {
  formatDurationVi,
  formatKwh,
  formatLocalDateKey,
  formatVnd,
  formatWatts,
} from '../lib/format';
import { formatDayStepperLabel, shiftDateKey } from '../lib/dailyHistory';
import {
  resolveAppHistoryBuckets,
  type AppCategoryId,
  type AppChartMetric,
  type AppHistoryScopeKind,
} from '../lib/appCategories';
import { aggregateAppUsage, AppUsageList, type AppSortMode } from '../components/AppUsageList';
import { AppCategoryChart } from '../components/AppCategoryChart';
import { DayCalendarPicker } from '../components/DayCalendarPicker';
import { LiveRunningAppsCard } from '../components/LiveRunningAppsCard';
import type { MetricMode } from '../components/ScreenTimeChart';
import { SegmentedControl, TextInput, UiIcon } from '../ui';

export type AppHistoryScope = AppHistoryScopeKind;
type AppHistoryViewMode = 'list' | 'chart';

interface AppsViewProps {
  snapshot: LiveSnapshot | null;
  history: HistoryPayload;
  settings: AppSettings;
  metricMode: MetricMode;
  onMetricModeChange: (m: MetricMode) => void;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
}

export function AppsView({
  snapshot,
  history,
  settings,
  metricMode,
  onMetricModeChange,
  onUpdateSettings,
}: AppsViewProps) {
  const [scope, setScope] = useState<AppHistoryScope>('today');
  const [selectedDate, setSelectedDate] = useState<string | null>(null);
  const [dayPickerOpen, setDayPickerOpen] = useState(false);
  const [viewMode, setViewMode] = useState<AppHistoryViewMode>('list');
  const [sortMode, setSortMode] = useState<AppSortMode>('power');
  const [selectedCategory, setSelectedCategory] = useState<AppCategoryId | null>(null);
  const [hideBgOverride, setHideBgOverride] = useState<boolean | null>(null);
  const [query, setQuery] = useState('');
  const searchRef = useRef<HTMLInputElement>(null);

  const now = new Date();
  const todayKey = formatLocalDateKey(now);
  const yesterdayKey = shiftDateKey(todayKey, -1);
  const curHour = now.getHours();
  const currentYearPrefix = `${now.getFullYear()}-`;
  const weekStart = formatLocalDateKey(
    new Date(now.getFullYear(), now.getMonth(), now.getDate() - 6)
  );
  const billingCycle = useMemo(
    () => getCurrentBillingCycle(new Date(), settings.billingStartDay),
    [todayKey, settings.billingStartDay]
  );

  const effectiveRate = useMemo(() => {
    const mKwh = Math.max(
      snapshot?.monthKwh ?? 0,
      history.days
        .filter((d) => d.date >= billingCycle.startDateKey && d.date <= billingCycle.endDateKey)
        .reduce((a, d) => a + d.kwh, 0)
    );
    return mKwh > 0.05
      ? calculatePcElectricityCost(mKwh, settings).effectiveRateVndPerKwh
      : getMarginalRateVndPerKwh(mKwh, settings);
  }, [history.days, billingCycle, snapshot?.monthKwh, settings]);

  const { buckets, isViewingPastDay } = useMemo(
    () =>
      resolveAppHistoryBuckets({
        days: history.days,
        scope,
        selectedDate,
        todayKey,
        curHour,
        weekStart,
        billingStartDateKey: billingCycle.startDateKey,
        currentYearPrefix,
      }),
    [
      history.days,
      scope,
      selectedDate,
      todayKey,
      curHour,
      weekStart,
      billingCycle.startDateKey,
      currentYearPrefix,
    ]
  );

  const activeDateKeyForPicker =
    isViewingPastDay && selectedDate ? selectedDate : todayKey;

  const handleSelectScope = useCallback((nextScope: AppHistoryScope) => {
    setDayPickerOpen(false);
    setSelectedDate(null);
    setScope(nextScope);
  }, []);

  const handleSelectCalendarDate = useCallback(
    (dateKey: string) => {
      setDayPickerOpen(false);
      if (dateKey === todayKey) {
        setSelectedDate(null);
        setScope('today');
      } else if (dateKey < todayKey) {
        setSelectedDate(dateKey);
      }
    },
    [todayKey]
  );

  const handleStepDay = useCallback(
    (delta: -1 | 1) => {
      setDayPickerOpen(false);
      const next = shiftDateKey(activeDateKeyForPicker, delta);
      if (next >= todayKey) {
        setSelectedDate(null);
        setScope('today');
      } else {
        setSelectedDate(next);
      }
    },
    [activeDateKeyForPicker, todayKey]
  );

  const handleToggleDayPicker = useCallback(() => {
    setDayPickerOpen((v) => !v);
  }, []);

  const handleCloseDayPicker = useCallback(() => {
    setDayPickerOpen(false);
  }, []);

  const activeMetric: AppChartMetric = sortMode === 'time' ? 'time' : metricMode;
  const handleActiveMetricChange = useCallback(
    (next: AppChartMetric) => {
      if (next === 'time') {
        setSortMode('time');
      } else {
        setSortMode('power');
        onMetricModeChange(next);
      }
    },
    [onMetricModeChange]
  );

  // In time mode, default to hiding Windows OS background services (SRUM FaceTime inflates OS services)
  // while preserving user's explicit toggle choice once clicked.
  const hideBackgroundSystem = hideBgOverride ?? activeMetric === 'time';
  const handleToggleHideBackground = useCallback(() => {
    setHideBgOverride((prev) => !(prev ?? activeMetric === 'time'));
  }, [activeMetric]);

  const handleChangeAppCategory = useCallback(
    (appKey: string, nextCategory: AppCategoryId | null) => {
      const nextMap: Record<string, AppCategoryId> = {
        ...(settings.customAppCategories ?? {}),
      };
      if (nextCategory === null) {
        delete nextMap[appKey];
      } else {
        nextMap[appKey] = nextCategory;
      }
      onUpdateSettings({ customAppCategories: nextMap });
    },
    [settings.customAppCategories, onUpdateSettings]
  );

  const rows = useMemo(
    () =>
      aggregateAppUsage(
        buckets,
        isViewingPastDay ? [] : snapshot?.apps ?? [],
        history.appIcons,
        effectiveRate
      ),
    [buckets, isViewingPastDay, snapshot?.apps, history.appIcons, effectiveRate]
  );

  const topLiveNow = snapshot?.apps.reduce(
    (top, row) => (row.watts > top.watts ? row : top),
    snapshot.apps[0]
  );
  const topPower = rows.reduce((top, row) => (row.kwh > top.kwh ? row : top), rows[0]);
  const topUsed = rows.reduce(
    (top, row) => (row.foregroundSec > top.foregroundSec ? row : top),
    rows[0]
  );

  const periodLabel = useMemo(() => {
    if (isViewingPastDay && selectedDate) {
      const label = formatDayStepperLabel(selectedDate, todayKey);
      return selectedDate === yesterdayKey ? `Hôm qua · ${label}` : label;
    }
    return {
      hour: `Từ ${String(curHour).padStart(2, '0')}:00`,
      today: 'Hôm nay',
      week: '7 ngày qua',
      month: billingCycle.shortLabel,
      year: `Năm ${now.getFullYear()}`,
    }[scope];
  }, [isViewingPastDay, selectedDate, todayKey, yesterdayKey, curHour, billingCycle.shortLabel, scope, now]);

  const liveTodayKwhQuant = Math.round((snapshot?.todayKwh ?? 0) * 1000) / 1000;
  const liveTodayCostQuant = Math.round(snapshot?.todayCostVnd ?? 0);

  return (
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between gap-4">
        <h1 className="text-[24px] font-semibold tracking-tight">Ứng dụng</h1>
        <SegmentedControl
          id="apps-metric-mode"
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

      <LiveRunningAppsCard
        apps={snapshot?.apps ?? []}
        appIcons={history.appIcons}
        effectiveRateVndPerKwh={effectiveRate}
        metricMode={metricMode}
        highlight={
          topLiveNow && topLiveNow.watts > 0 ? (
            <span
              className="inline-flex items-center gap-1.5 min-w-0 text-[12px] text-[var(--text-secondary)]"
              title={`${topLiveNow.name} · CPU ${formatWatts(topLiveNow.cpuWatts)} · GPU ${formatWatts(topLiveNow.gpuWatts)}`}
            >
              <UiIcon name="pulse" size={15} weight="bold" color="var(--accent-energy)" />
              <span className="shrink-0">Cao nhất</span>
              <strong className="truncate font-semibold text-[var(--text-primary)]">
                {topLiveNow.name}
              </strong>
              <span className="shrink-0 font-mono-num">{formatWatts(topLiveNow.watts)}</span>
            </span>
          ) : undefined
        }
      />

      <section className="ios-card p-5 flex flex-col gap-4 @container">
        {/* Unified History Header: Title + View Switch (List / Circular Chart) + Metric Switch */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-[15px] font-semibold tracking-tight text-[var(--text-primary)]">
              Lịch sử sử dụng · {periodLabel}
            </h2>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <SegmentedControl<AppHistoryViewMode>
              id="apps-history-view-mode"
              size="sm"
              value={viewMode}
              onChange={setViewMode}
              options={[
                {
                  value: 'list',
                  label: 'Danh sách',
                  icon: 'list',
                },
                {
                  value: 'chart',
                  label: 'Biểu đồ tròn',
                  icon: 'donut',
                  accentColor: 'var(--accent-energy)',
                },
              ]}
            />

            <SegmentedControl<AppChartMetric>
              id="apps-history-metric"
              size="sm"
              value={activeMetric}
              onChange={handleActiveMetricChange}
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
                {
                  value: 'time',
                  label: 'Thời gian',
                  icon: 'metric.time',
                },
              ]}
            />
          </div>
        </div>

        {/* Scope Bar + Calendar Picker (for daily history right inside Apps tab) + List Search */}
        <div className="flex flex-wrap items-center justify-between gap-2.5">
          <div className="flex flex-wrap items-center gap-2">
            <SegmentedControl<AppHistoryScope>
              id="apps-scope"
              size="sm"
              value={isViewingPastDay ? ('__calendar_day__' as AppHistoryScope) : scope}
              onChange={handleSelectScope}
              options={[
                { value: 'hour', label: 'Giờ này' },
                { value: 'today', label: 'Hôm nay' },
                { value: 'week', label: '7 ngày' },
                { value: 'month', label: settings.billingStartDay > 1 ? 'Kỳ này' : 'Tháng này' },
                { value: 'year', label: 'Năm nay' },
              ]}
            />

            <DayCalendarPicker
              activeDateKey={activeDateKeyForPicker}
              todayKey={todayKey}
              isViewingPastDay={isViewingPastDay}
              days={history.days}
              effectiveRateVndPerKwh={effectiveRate}
              liveTodayKwh={liveTodayKwhQuant}
              liveTodayCostVnd={liveTodayCostQuant}
              isOpen={dayPickerOpen}
              onToggleOpen={handleToggleDayPicker}
              onClose={handleCloseDayPicker}
              onSelectDate={handleSelectCalendarDate}
              onStepDay={handleStepDay}
            />
          </div>

          {viewMode === 'list' && (
            <TextInput
              ref={searchRef}
              type="text"
              size="sm"
              leadingIcon="search"
              clearable
              onClear={() => {
                searchRef.current?.focus();
                setQuery('');
              }}
              aria-label="Tìm trong lịch sử ứng dụng"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') setQuery('');
              }}
              placeholder="Tên ứng dụng hoặc tệp .exe"
              wrapperClassName="flex-1 min-w-[190px] max-w-[284px]"
            />
          )}
        </div>

        {/* Body: Circular Chart (Category Overview <-> Category App Drill-Down) OR Classic List */}
        {viewMode === 'chart' ? (
          <AppCategoryChart
            apps={rows}
            metric={activeMetric}
            selectedCategory={selectedCategory}
            onSelectCategory={setSelectedCategory}
            hideBackgroundSystem={hideBackgroundSystem}
            onToggleHideBackgroundSystem={handleToggleHideBackground}
            customAppCategories={settings.customAppCategories}
            onChangeAppCategory={handleChangeAppCategory}
            onSwitchToEnergy={() => handleActiveMetricChange('energy')}
            onResetToday={isViewingPastDay ? () => handleSelectCalendarDate(todayKey) : undefined}
            periodLabel={periodLabel}
          />
        ) : (
          <>
            {rows.length > 0 && !query.trim() && (
              <div className="grid grid-cols-2 divide-x divide-[var(--border-hairline)] border-y border-[var(--border-hairline)] py-3 text-[12px]">
                <div className="pr-5 min-w-0">
                  <div className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                    <UiIcon name="metric.energy" size={14} weight="fill" color="var(--accent-energy)" />
                    Tiêu thụ nhiều nhất
                  </div>
                  <div className="mt-1 flex items-center justify-between gap-3">
                    <span className="truncate font-semibold text-[13.5px]" title={topPower.name}>
                      {topPower.kwh > 0 ? topPower.name : 'Chưa ghi nhận'}
                    </span>
                    {topPower.kwh > 0 && (
                      <span className="font-mono-num shrink-0">
                        {formatKwh(topPower.kwh, true)} · {formatVnd(topPower.costVnd)}
                      </span>
                    )}
                  </div>
                </div>
                <div className="pl-5 min-w-0">
                  <div className="flex items-center gap-1.5 text-[var(--text-secondary)]">
                    <UiIcon name="metric.time" size={14} weight="bold" /> Sử dụng lâu nhất
                  </div>
                  <div className="mt-1 flex items-center justify-between gap-3">
                    <span className="truncate font-semibold text-[13.5px]" title={topUsed.name}>
                      {topUsed.foregroundSec > 0 ? topUsed.name : 'Chưa ghi nhận'}
                    </span>
                    {topUsed.foregroundSec > 0 && (
                      <span className="font-mono-num shrink-0">
                        {formatDurationVi(topUsed.foregroundSec)}
                      </span>
                    )}
                  </div>
                </div>
              </div>
            )}

            <AppUsageList
              apps={rows}
              query={query}
              metricMode={metricMode}
              sortMode={sortMode}
              onSortChange={setSortMode}
              embedded
              hideHeader
              customAppCategories={settings.customAppCategories}
              onChangeAppCategory={handleChangeAppCategory}
              emptyMessage={
                isViewingPastDay
                  ? `Chưa có dữ liệu ứng dụng trong ${periodLabel.toLowerCase()}.`
                  : 'Chưa có dữ liệu ứng dụng trong khoảng thời gian này.'
              }
            />
          </>
        )}
      </section>
    </div>
  );
}
