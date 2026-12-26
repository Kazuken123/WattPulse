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
  classifyApp,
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
import { ChoiceChip, SegmentedControl, SurfaceCard, TextInput, UiIcon } from '../ui';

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
  onMetricModeChange: _onMetricModeChange,
  onUpdateSettings,
}: AppsViewProps) {
  // Independent local unit controls so switching History metric never silently alters Live or Overview.
  const [liveMetricMode, setLiveMetricMode] = useState<MetricMode>(metricMode);
  const [historyEnergyOrCost, setHistoryEnergyOrCost] = useState<MetricMode>(metricMode);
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

  const activeMetric: AppChartMetric = sortMode === 'time' ? 'time' : historyEnergyOrCost;
  const handleActiveMetricChange = useCallback((next: AppChartMetric) => {
    if (next === 'time') {
      setSortMode('time');
    } else {
      setSortMode('power');
      setHistoryEnergyOrCost(next);
    }
  }, []);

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

  // Synchronize the background system process filter across BOTH List and Donut views
  const { listRows, hiddenBackgroundCount } = useMemo(() => {
    let hidden = 0;
    const filtered: typeof rows = [];
    for (const row of rows) {
      const cls = classifyApp(row, settings.customAppCategories);
      if (cls.isBackgroundSystem) {
        hidden++;
        if (hideBackgroundSystem) continue;
      }
      filtered.push(row);
    }
    return { listRows: filtered, hiddenBackgroundCount: hidden };
  }, [rows, settings.customAppCategories, hideBackgroundSystem]);

  const topLiveNow = snapshot?.apps.reduce(
    (top, row) => (row.watts > top.watts ? row : top),
    snapshot.apps[0]
  );
  const topPower = listRows.reduce((top, row) => (row.kwh > top.kwh ? row : top), listRows[0]);
  const topUsed = listRows.reduce(
    (top, row) => (row.foregroundSec > top.foregroundSec ? row : top),
    listRows[0]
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
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h1 className="text-[24px] font-semibold tracking-tight">Ứng dụng</h1>
        <span className="text-[12px] text-[var(--text-secondary)]">
          Đang chạy và lịch sử sử dụng có bộ chọn đơn vị riêng
        </span>
      </div>

      <LiveRunningAppsCard
        apps={snapshot?.apps ?? []}
        appIcons={history.appIcons}
        effectiveRateVndPerKwh={effectiveRate}
        metricMode={liveMetricMode}
        onMetricModeChange={setLiveMetricMode}
        totalWallWatts={snapshot?.wallWatts}
        highlight={
          topLiveNow && topLiveNow.watts > 0 ? (
            <span
              className="hidden min-[1040px]:inline-flex items-center gap-1.5 min-w-0 text-[12px] text-[var(--text-secondary)]"
              title={`${topLiveNow.name} · CPU ${formatWatts(topLiveNow.cpuWatts)} · GPU ${formatWatts(topLiveNow.gpuWatts)}`}
            >
              <UiIcon name="pulse" size={14} weight="bold" color="var(--accent-energy)" />
              <span className="shrink-0">Cao nhất:</span>
              <strong className="truncate max-w-[140px] font-semibold text-[var(--text-primary)]">
                {topLiveNow.name}
              </strong>
              <span className="shrink-0 font-mono-num">{formatWatts(topLiveNow.watts)}</span>
            </span>
          ) : undefined
        }
      />

      <SurfaceCard padding="md" className="flex flex-col gap-4 @container">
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
            <div className="flex flex-wrap items-center justify-between gap-2.5 border-y border-[var(--border-hairline)] py-2.5 text-[12px] text-[var(--text-secondary)]">
              <span>
                {hideBackgroundSystem && hiddenBackgroundCount > 0
                  ? `Đang hiển thị ${listRows.length} ứng dụng (đã ẩn ${hiddenBackgroundCount} tiến trình nền · tổng % tính sau lọc).`
                  : `Đang hiển thị ${listRows.length} ứng dụng · tỷ trọng tính trên tổng ứng dụng trong ${periodLabel.toLowerCase()}.`}
              </span>
              <ChoiceChip
                active={hideBackgroundSystem}
                onClick={handleToggleHideBackground}
                leadingIcon={hideBackgroundSystem ? 'eye.off' : 'eye'}
                title="Đồng bộ bộ lọc tiến trình nền giữa Danh sách và Biểu đồ tròn"
                className={
                  hideBackgroundSystem
                    ? ''
                    : 'bg-[var(--ui-surface-subtle)] hover:bg-[var(--ui-surface-hover)]'
                }
              >
                {hideBackgroundSystem
                  ? `Đang ẩn nền (${hiddenBackgroundCount})`
                  : 'Ẩn tiến trình nền'}
              </ChoiceChip>
            </div>

            {listRows.length > 0 && !query.trim() && (
              <div className="grid grid-cols-1 sm:grid-cols-2 divide-y sm:divide-y-0 sm:divide-x divide-[var(--border-hairline)] border-b border-[var(--border-hairline)] pb-3 text-[12px]">
                <div className="pb-2.5 sm:pb-0 sm:pr-5 min-w-0">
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
                <div className="pt-2.5 sm:pt-0 sm:pl-5 min-w-0">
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
              apps={listRows}
              query={query}
              metricMode={historyEnergyOrCost}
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
      </SurfaceCard>
    </div>
  );
}
