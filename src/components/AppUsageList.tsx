import { useMemo, useState, type ReactNode } from 'react';
import type {
  AppAccumulated,
  AppCategoryId,
  AppLiveMetric,
  HistoryDataSource,
  HourAppAccumulated,
} from '../types/telemetry';
import type { MetricMode } from './ScreenTimeChart';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';
import { kwhToVnd } from '../lib/tariff';
import {
  APP_CATEGORIES,
  APP_CATEGORY_LIST,
  classifyApp,
  getAppDisplayName,
  getCustomCategoryOverride,
  mergeDetectedCategory,
} from '../lib/appCategories';
import {
  AppIcon,
  Button,
  Collapsible,
  getAppCategoryIconName,
  ProgressBar,
  SegmentedControl,
  Select,
  UiIcon,
  type SelectOption,
  type UiVars,
} from '../ui';

export { AppIcon };

export type AppSortMode = 'power' | 'time';

export interface DisplayAppRow {
  appKey: string;
  name: string;
  exeName: string;
  kwh: number;
  costVnd: number;
  foregroundSec: number;
  backgroundSec: number;
  avgWatts: number;
  liveWatts: number;
  peakWatts: number;
  cpuKwh: number;
  gpuKwh: number;
  isForeground: boolean;
  category?: AppCategoryId;
  iconBase64?: string;
  source?: HistoryDataSource;
}

// Hour buckets lack sample counts. Daily averages must be weighted across the entire period.
export function aggregateAppUsage(
  buckets: Array<Record<string, HourAppAccumulated | AppAccumulated>>,
  liveApps: AppLiveMetric[],
  appIcons: Record<string, string>,
  effectiveRate: number
): DisplayAppRow[] {
  const liveMap = new Map(liveApps.map((app) => [app.appKey, app]));
  const totals = new Map<string, AppAccumulated>();
  for (const bucket of buckets) {
    for (const acc of Object.values(bucket ?? {})) {
      let row = totals.get(acc.appKey);
      if (!row) {
        row = { ...acc, samples: 0, sumWatts: 0 };
        totals.set(acc.appKey, row);
      } else {
        row.kwh += acc.kwh;
        row.foregroundSec += acc.foregroundSec;
        row.backgroundSec += acc.backgroundSec;
        row.cpuKwh += acc.cpuKwh;
        row.gpuKwh += acc.gpuKwh;
        row.peakWatts = Math.max(row.peakWatts, acc.peakWatts);
        row.category = mergeDetectedCategory(row.category, acc.category);
        if (row.source !== acc.source) row.source = 'mixed';
      }
      if ('samples' in acc && acc.samples > 0) {
        row.samples += acc.samples;
        row.sumWatts += acc.sumWatts;
      }
    }
  }
  return Array.from(totals.values(), (row) => {
    const live = liveMap.get(row.appKey);
    const duration = row.foregroundSec + row.backgroundSec;
    return {
      ...row,
      name: getAppDisplayName(row),
      costVnd: kwhToVnd(row.kwh, effectiveRate),
      avgWatts:
        duration > 0 && row.kwh > 0
          ? (row.kwh * 3_600_000) / duration
          : row.samples > 0
            ? row.sumWatts / row.samples
            : 0,
      liveWatts: live?.watts ?? 0,
      isForeground: Boolean(live?.isForeground),
      category: mergeDetectedCategory(row.category, live?.category),
      iconBase64: appIcons[row.appKey] ?? live?.iconBase64,
    };
  });
}

interface AppUsageListProps {
  apps: DisplayAppRow[];
  metricMode: MetricMode;
  sortMode: AppSortMode;
  onSortChange: (mode: AppSortMode) => void;
  title?: string;
  subtitle?: string;
  emptyMessage?: string;
  headerExtra?: ReactNode;
  maxItems?: number;
  onViewAll?: () => void;
  query?: string;
  embedded?: boolean;
  hideHeader?: boolean;
  customAppCategories?: Record<string, AppCategoryId>;
  onChangeAppCategory?: (appKey: string, category: AppCategoryId | null) => void;
}

/**
 * Inheritable App Category inline selector built on the shared `Select` + Icon bundle
 * (replaces the old native HTML `<select>` with portal-anchored motion, category icons,
 * spring hover highlight, and spring checkmark).
 */
export function AppCategoryInlineEditor({
  app,
  customAppCategories,
  onChangeCategory,
  vars,
}: {
  app: DisplayAppRow;
  customAppCategories?: Record<string, AppCategoryId>;
  onChangeCategory: (appKey: string, category: AppCategoryId | null) => void;
  vars?: UiVars;
}) {
  const { category: currentCat } = classifyApp(app, customAppCategories);
  const manualOverride = getCustomCategoryOverride(app.appKey, customAppCategories);
  const activeMeta = APP_CATEGORIES[currentCat];

  const categoryOptions = useMemo<SelectOption<AppCategoryId>[]>(
    () =>
      APP_CATEGORY_LIST.map((meta) => ({
        value: meta.id,
        label: meta.label,
        icon: getAppCategoryIconName(meta.id),
        color: meta.color,
      })),
    []
  );

  return (
    <div className="mt-2.5 pt-2.5 border-t border-[var(--ui-border)] flex flex-wrap items-center justify-between gap-2 text-[12px]">
      <div className="flex items-center gap-2 min-w-0">
        <span className="text-[var(--ui-text-muted)]">Danh mục</span>
        <span
          className="h-2 w-2 rounded-full shrink-0"
          style={{ backgroundColor: activeMeta.color }}
        />
        <span className="text-[11px] text-[var(--ui-text-subtle)]">
          {manualOverride ? 'Đã chỉnh thủ công' : 'Tự nhận diện'}
        </span>
      </div>
      <div className="flex items-center gap-1.5">
        <Select<AppCategoryId>
          ariaLabel={`Đổi danh mục cho ${app.name}`}
          value={currentCat}
          options={categoryOptions}
          onChange={(nextCat) => onChangeCategory(app.appKey, nextCat)}
          size="xs"
          align="right"
          triggerVariant="field"
          optionLayout="compact"
          matchTriggerWidth={false}
          popoverWidth={228}
          popoverMaxWidth={256}
          header="Danh mục ứng dụng"
          animateTriggerValue
          staggerOptions
          vars={{ accent: activeMeta.color, ...vars }}
          className="min-w-[162px]"
        />
        {manualOverride && (
          <Button
            size="xs"
            variant="subtle"
            onClick={() => onChangeCategory(app.appKey, null)}
            title="Quay lại tự động nhận diện danh mục"
            className="text-[var(--ui-text-muted)] hover:text-[var(--ui-text)]"
          >
            Tự động
          </Button>
        )}
      </div>
    </div>
  );
}

function normalizeSearch(value: string) {
  return value.toLowerCase().normalize('NFD').replace(/\p{M}/gu, '').replace(/đ/g, 'd');
}

export function getUsageListColumnLabels(sortMode: AppSortMode, metricMode: MetricMode) {
  if (sortMode === 'time') {
    return {
      barLabel: 'Tỷ trọng thời gian sử dụng',
      valueLabel: 'Thời gian',
    };
  }
  if (metricMode === 'cost') {
    return {
      barLabel: 'Tỷ trọng tổng tiền điện tích lũy',
      valueLabel: 'Tổng tiền điện',
    };
  }
  return {
    barLabel: 'Tỷ trọng tổng điện năng tích lũy',
    valueLabel: 'Tổng điện năng',
  };
}

export function formatLivePowerBadge(liveWatts: number): string | null {
  if (liveWatts < 0.5) return null;
  return `Hiện tại ${formatWatts(liveWatts, 1)}`;
}

export function AppUsageList({
  apps,
  metricMode,
  sortMode,
  onSortChange,
  title,
  subtitle,
  emptyMessage,
  headerExtra,
  maxItems,
  onViewAll,
  query = '',
  embedded = false,
  hideHeader = false,
  customAppCategories,
  onChangeAppCategory,
}: AppUsageListProps) {
  const [expandedKey, setExpandedKey] = useState<string | null>(null);
  const search = normalizeSearch(query.trim());
  const sorted = apps
    .filter(
      (app) => !search || normalizeSearch(`${app.name} ${app.exeName}`).includes(search)
    )
    .sort((a, b) => {
      if (sortMode === 'time' && a.foregroundSec !== b.foregroundSec) {
        return b.foregroundSec - a.foregroundSec;
      }
      return b.kwh - a.kwh || a.name.localeCompare(b.name, 'vi');
    });

  const visible = maxItems ? sorted.slice(0, maxItems) : sorted;
  // Searching or showing the top rows must never change the reference total.
  const totalKwh = apps.reduce((acc, a) => acc + a.kwh, 0);
  const totalFgSec = apps.reduce((acc, a) => acc + a.foregroundSec, 0);
  const sortByTime = sortMode === 'time';
  const total = sortByTime ? totalFgSec : totalKwh;
  const barColor = !sortByTime && metricMode === 'cost' ? 'var(--accent-cost)' : 'var(--accent-energy)';
  const { barLabel, valueLabel } = getUsageListColumnLabels(sortMode, metricMode);

  return (
    <section className={embedded ? 'flex flex-col @container' : 'ios-card p-5 flex flex-col @container'}>
      {!hideHeader && (
        <div className="flex flex-wrap items-center justify-between gap-3 mb-3">
          <div>
            <h2 className="text-[15px] font-semibold tracking-tight text-[var(--ui-text)]">
              {title ?? 'Lịch sử ứng dụng'}
            </h2>
            {subtitle && <p className="text-[12px] text-[var(--ui-text-muted)] mt-0.5">{subtitle}</p>}
          </div>
          <SegmentedControl
            id={`app-sort-mode-${maxItems ?? 'all'}`}
            size="sm"
            value={sortMode}
            onChange={onSortChange}
            options={[
              {
                value: 'power',
                label: metricMode === 'cost' ? 'Chi phí' : 'Tiêu thụ',
                icon: 'metric.energy',
              },
              {
                value: 'time',
                label: 'Thời gian',
                icon: 'metric.time',
              },
            ]}
          />
        </div>
      )}

      {headerExtra && <div className="mb-2">{headerExtra}</div>}

      {visible.length === 0 ? (
        <p role="status" className="py-10 text-center text-[13px] text-[var(--ui-text-muted)]">
          {search
            ? 'Không tìm thấy ứng dụng. Hãy thử tên khác hoặc tên tệp .exe.'
            : emptyMessage ?? 'Chưa có dữ liệu ứng dụng trong khoảng thời gian này.'}
        </p>
      ) : (
        <>
          <div className="flex items-center justify-between gap-3 text-[11.5px] text-[var(--ui-text-muted)] border-b border-[var(--ui-border)] pb-2 mb-0.5 px-1.5">
            <span>{barLabel}</span>
            <span className="shrink-0 pr-5">{valueLabel}</span>
          </div>
          <div className="divide-y divide-[var(--ui-border)]">
            {visible.map((app) => {
              const isOpen = expandedKey === app.appKey;
              const share = total > 0 ? ((sortByTime ? app.foregroundSec : app.kwh) / total) * 100 : 0;
              const shareLabel = share > 0 && share < 1 ? '<1%' : `${Math.round(share)}%`;
              const cpuGpuTotal = app.cpuKwh + app.gpuKwh;
              const cpuFrac = cpuGpuTotal > 0 ? Math.round((app.cpuKwh / cpuGpuTotal) * 100) : null;
              const energyOrCost = metricMode === 'cost' ? formatVnd(app.costVnd) : formatKwh(app.kwh, true);
              const liveBadge = formatLivePowerBadge(app.liveWatts);
              const barTooltip = sortByTime
                ? `Chiếm ${shareLabel} tổng thời gian sử dụng trong kỳ (${formatDurationVi(app.foregroundSec)})`
                : `Chiếm ${shareLabel} tổng ${metricMode === 'cost' ? 'tiền điện' : 'điện năng'} tích lũy trong kỳ (${energyOrCost})`;

              return (
                <div key={app.appKey} className="py-1">
                  <button
                    type="button"
                    aria-expanded={isOpen}
                    onClick={() => setExpandedKey(isOpen ? null : app.appKey)}
                    className="w-full flex items-center gap-2 @[480px]:gap-3 text-left rounded-lg px-1.5 py-2 hover:bg-[var(--ui-surface-hover)] transition-colors cursor-pointer"
                  >
                    <AppIcon src={app.iconBase64} />
                    <span className="flex-1 min-w-0">
                      <span className="flex items-center gap-2">
                        <span className="truncate text-[13px] font-medium" title={app.name}>
                          {app.name}
                        </span>
                        {app.isForeground && (
                          <span className="shrink-0 text-[11px] text-[var(--accent-cost)]">
                            Đang dùng
                          </span>
                        )}
                        {liveBadge && (
                          <span
                            title="Công suất tức thời lúc này — thanh % bên dưới thể hiện tỷ trọng tổng tích lũy trong kỳ"
                            className="hidden @[480px]:inline-flex items-center gap-1 rounded-full bg-[var(--ui-surface-subtle)] px-1.5 py-0.5 font-mono-num whitespace-nowrap text-[10.5px] text-[var(--ui-text-muted)]"
                          >
                            <span
                              className="h-1.5 w-1.5 rounded-full bg-[var(--accent-cost)]/80"
                              aria-hidden="true"
                            />
                            {liveBadge}
                          </span>
                        )}
                      </span>
                      <span className="mt-1 flex items-center gap-2.5" title={barTooltip}>
                        <ProgressBar value={share} color={barColor} size="xs" className="flex-1" />
                        <span className="font-mono-num text-[11px] text-[var(--ui-text-muted)] w-8 text-right">
                          {shareLabel}
                        </span>
                      </span>
                    </span>
                    <span className="shrink-0 w-28 @[480px]:w-32 text-right">
                      <span className="block font-mono-num text-[13px] font-semibold">
                        {sortByTime ? formatDurationVi(app.foregroundSec) : energyOrCost}
                      </span>
                      <span className="block text-[11.5px] text-[var(--ui-text-muted)] font-tabular">
                        {sortByTime
                          ? energyOrCost
                          : app.foregroundSec > 0
                            ? `Sử dụng ${formatDurationVi(app.foregroundSec)}`
                            : `Chạy nền ${formatDurationVi(app.backgroundSec)}`}
                      </span>
                    </span>
                    <UiIcon
                      name="caret.down"
                      size={14}
                      rotate={isOpen ? 180 : 0}
                      className="text-[var(--ui-text-muted)]"
                    />
                  </button>

                  <Collapsible open={isOpen}>
                    <div className="my-1 rounded-lg bg-[var(--ui-surface-subtle)]/60 p-3 text-[12px]">
                      <dl className="grid @[560px]:grid-cols-3 gap-2">
                        <div className="flex @[560px]:block justify-between gap-2">
                          <dt className="text-[var(--ui-text-muted)]">Trung bình / Đỉnh</dt>
                          <dd className="font-mono-num">
                            {formatWatts(app.avgWatts)} / {formatWatts(app.peakWatts)}
                          </dd>
                        </div>
                        <div className="flex @[560px]:block justify-between gap-2">
                          <dt className="text-[var(--ui-text-muted)]">Tỷ lệ CPU / GPU</dt>
                          <dd className="font-mono-num">
                            {cpuFrac === null ? 'Chưa có dữ liệu' : `${cpuFrac}% / ${100 - cpuFrac}%`}
                          </dd>
                        </div>
                        <div className="flex @[560px]:block justify-between gap-2">
                          <dt className="text-[var(--ui-text-muted)]">Sử dụng / Chạy nền</dt>
                          <dd className="font-mono-num">
                            {formatDurationVi(app.foregroundSec)} / {formatDurationVi(app.backgroundSec)}
                          </dd>
                        </div>
                      </dl>
                      {onChangeAppCategory && (
                        <AppCategoryInlineEditor
                          app={app}
                          customAppCategories={customAppCategories}
                          onChangeCategory={onChangeAppCategory}
                        />
                      )}
                      <div className="mt-2 pt-2 border-t border-[var(--ui-border)] flex flex-wrap gap-x-3 gap-y-1 justify-between text-[11.5px] text-[var(--ui-text-muted)]">
                        <span className="font-mono-num break-all select-text">{app.exeName}</span>
                        <span>
                          {app.source === 'srum-taskmgr'
                            ? 'Windows SRUM · Chỉ ghi nhận CPU'
                            : app.source === 'mixed'
                              ? 'WattPulse và lịch sử Windows'
                              : app.source === 'windows-eventlog'
                                ? 'Nhật ký Windows'
                                : 'WattPulse · CPU, GPU và RAM'}
                        </span>
                      </div>
                    </div>
                  </Collapsible>
                </div>
              );
            })}
          </div>
        </>
      )}

      {onViewAll && maxItems && sorted.length > maxItems && (
        <button
          type="button"
          onClick={onViewAll}
          className="mt-2 py-1.5 inline-flex items-center justify-center gap-1.5 text-[12.5px] font-medium text-[var(--accent-energy)] hover:underline cursor-pointer"
        >
          Xem tất cả {sorted.length} ứng dụng <UiIcon name="arrow.right" size={14} weight="bold" />
        </button>
      )}
    </section>
  );
}
