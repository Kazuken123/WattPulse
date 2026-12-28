import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import {
  motion,
  useMotionValueEvent,
  useReducedMotion,
  useSpring,
} from 'motion/react';
import { AppCategoryInlineEditor, type DisplayAppRow } from './AppUsageList';
import {
  AppIcon,
  Button,
  ChoiceChip,
  Collapsible,
  getAppCategoryIconName,
  IconBadge,
  ProgressBar,
  UI_EASE,
  UI_SPRING,
  UiIcon,
} from '../ui';
import {
  buildCategoryBreakdown,
  buildCategoryDetailBreakdown,
  computeAppWallReconciliation,
  computeExpandedDonutSlicePath,
  DONUT_CENTER,
  getAppMetricValue,
  type AppCategoryId,
  type AppChartMetric,
  type DonutSlice,
} from '../lib/appCategories';
import {
  allocateLargestRemainder,
  formatDurationVi,
  formatKwh,
  formatVnd,
  formatWatts,
} from '../lib/format';

interface AppCategoryChartProps {
  apps: DisplayAppRow[];
  metric: AppChartMetric;
  selectedCategory: AppCategoryId | null;
  onSelectCategory: (category: AppCategoryId | null) => void;
  hideBackgroundSystem: boolean;
  onToggleHideBackgroundSystem: () => void;
  customAppCategories?: Record<string, AppCategoryId>;
  onChangeAppCategory?: (appKey: string, category: AppCategoryId | null) => void;
  onSwitchToEnergy?: () => void;
  onResetToday?: () => void;
  periodLabel: string;
  wallTotalKwh?: number;
  computeTotalKwh?: number;
  effectiveRateVndPerKwh?: number;
  onOpenHardware?: () => void;
}

const SLICE_SPRING = UI_SPRING.donutSlice;

interface AnimatedDonutSliceProps {
  slice: DonutSlice;
  sliceCount: number;
  isHovered: boolean;
  dimmed: boolean;
}

const AnimatedDonutSlice = memo(function AnimatedDonutSlice({
  slice,
  sliceCount,
  isHovered,
  dimmed,
}: AnimatedDonutSliceProps) {
  const pathRef = useRef<SVGPathElement | null>(null);
  const reducedMotion = useReducedMotion();
  const expand = useSpring(isHovered ? 1 : 0, SLICE_SPRING);

  const computePath = useCallback(
    (progress: number) =>
      computeExpandedDonutSlicePath({
        startAngleDeg: slice.startAngleDeg,
        endAngleDeg: slice.endAngleDeg,
        sliceCount,
        expandProgress: progress,
      }),
    [slice.startAngleDeg, slice.endAngleDeg, sliceCount]
  );

  // Sync path immediately whenever slice geometry changes (day/metric/drill-down change)
  useLayoutEffect(() => {
    if (pathRef.current) {
      pathRef.current.setAttribute('d', computePath(expand.get()));
    }
  }, [computePath, expand]);

  useEffect(() => {
    if (reducedMotion) {
      expand.jump(isHovered ? 1 : 0);
    } else {
      expand.set(isHovered ? 1 : 0);
    }
  }, [isHovered, reducedMotion, expand]);

  // Update SVG path directly at 60fps during spring bloom without triggering React re-renders
  useMotionValueEvent(expand, 'change', (latest) => {
    if (pathRef.current) {
      pathRef.current.setAttribute('d', computePath(latest));
    }
  });

  const initialPath = computePath(isHovered ? 1 : 0);
  if (!initialPath) return null;

  return (
    <path
      ref={pathRef}
      d={initialPath}
      fill={slice.color}
      fillRule="evenodd"
      pointerEvents="none"
      style={{
        opacity: dimmed ? 0.42 : 1,
        transition: 'opacity 180ms ease, filter 180ms ease',
        filter: isHovered
          ? `brightness(1.08) drop-shadow(0 5px 12px color-mix(in srgb, ${slice.color} 42%, transparent))`
          : 'none',
      }}
    />
  );
});

function formatSharePct(pct: number, hasOtherPositive = false): string {
  if (!Number.isFinite(pct) || pct <= 0) return '0%';
  if (pct < 1) return '<1%';
  if (hasOtherPositive && pct > 99 && pct < 100) return '>99%';
  return `${Math.round(pct)}%`;
}

function formatChartEnergy(kwh: number): string {
  if (kwh > 0 && kwh < 0.00005) return '<0,1 Wh';
  return formatKwh(kwh, true);
}

function formatPrimaryMetric(
  metric: AppChartMetric,
  kwh: number,
  costVnd: number,
  foregroundSec: number
): string {
  if (metric === 'cost') return formatVnd(costVnd);
  if (metric === 'time') return formatDurationVi(foregroundSec);
  return formatChartEnergy(kwh);
}

function formatSecondaryMetric(
  metric: AppChartMetric,
  kwh: number,
  costVnd: number,
  foregroundSec: number,
  suppressDuration = false
): string {
  if (metric === 'energy') {
    return !suppressDuration && foregroundSec > 0
      ? `${formatVnd(costVnd)} · ${formatDurationVi(foregroundSec)}`
      : formatVnd(costVnd);
  }
  if (metric === 'cost') {
    return !suppressDuration && foregroundSec > 0
      ? `${formatChartEnergy(kwh)} · ${formatDurationVi(foregroundSec)}`
      : formatChartEnergy(kwh);
  }
  return `${formatChartEnergy(kwh)} · ${formatVnd(costVnd)}`;
}

function formatCompactCenterSub(
  metric: AppChartMetric,
  kwh: number,
  costVnd: number,
  foregroundSec: number,
  suppressDuration = false
): string {
  if (metric === 'energy') {
    return !suppressDuration && foregroundSec > 0
      ? formatDurationVi(foregroundSec)
      : formatVnd(costVnd);
  }
  if (metric === 'cost') {
    return !suppressDuration && foregroundSec > 0
      ? formatDurationVi(foregroundSec)
      : formatChartEnergy(kwh);
  }
  return formatChartEnergy(kwh);
}

export const AppCategoryChart = memo(function AppCategoryChart({
  apps,
  metric,
  selectedCategory,
  onSelectCategory,
  hideBackgroundSystem,
  onToggleHideBackgroundSystem,
  customAppCategories,
  onChangeAppCategory,
  onSwitchToEnergy,
  onResetToday,
  periodLabel,
  wallTotalKwh,
  computeTotalKwh,
  effectiveRateVndPerKwh = 0,
  onOpenHardware,
}: AppCategoryChartProps) {
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);
  const [expandedAppKey, setExpandedAppKey] = useState<string | null>(null);

  // Reset hover/expanded state cleanly when switching drill-down level or metric
  useEffect(() => {
    setHoveredKey(null);
    setExpandedAppKey(null);
  }, [selectedCategory, metric]);

  // Allow Escape to return from category drill-down to category overview
  useEffect(() => {
    if (!selectedCategory) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onSelectCategory(null);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [selectedCategory, onSelectCategory]);

  const overview = useMemo(
    () =>
      buildCategoryBreakdown(apps, {
        metric,
        hideBackgroundSystem,
        customAppCategories,
      }),
    [apps, metric, hideBackgroundSystem, customAppCategories]
  );

  const detail = useMemo(
    () =>
      selectedCategory
        ? buildCategoryDetailBreakdown(apps, {
            categoryId: selectedCategory,
            metric,
            hideBackgroundSystem,
            customAppCategories,
            maxNamedSlices: 6,
          })
        : null,
    [apps, selectedCategory, metric, hideBackgroundSystem, customAppCategories]
  );

  const isDrilled = selectedCategory !== null;
  const activeSlices: DonutSlice[] = isDrilled ? detail?.slices ?? [] : overview.slices;

  const sliceColorByAppKey = useMemo(() => {
    const map = new Map<string, string>();
    if (!detail) return map;
    for (const s of detail.slices) {
      if (!s.isOtherGroup) {
        map.set(s.key, s.color);
      }
    }
    return map;
  }, [detail]);

  const hoveredSlice = useMemo(
    () => (hoveredKey ? activeSlices.find((s) => s.key === hoveredKey) ?? null : null),
    [hoveredKey, activeSlices]
  );

  const totalKwh = isDrilled ? detail?.totalKwh ?? 0 : overview.totalKwh;
  const totalCostVnd = isDrilled ? detail?.totalCostVnd ?? 0 : overview.totalCostVnd;
  const totalForegroundSec = isDrilled
    ? detail?.totalForegroundSec ?? 0
    : overview.totalForegroundSec;
  const totalMetricValue = isDrilled
    ? detail?.totalMetricValue ?? 0
    : overview.totalMetricValue;

  const reconciliation = useMemo(() => {
    if (wallTotalKwh === undefined || wallTotalKwh <= 0.0001 || metric === 'time') return null;
    return computeAppWallReconciliation({
      wallKwh: wallTotalKwh,
      visibleAppsKwh: overview.totalKwh,
      hiddenBackgroundKwh: hideBackgroundSystem ? overview.hiddenBackgroundKwh : 0,
      effectiveRateVndPerKwh,
      computeKwh: computeTotalKwh,
    });
  }, [
    wallTotalKwh,
    computeTotalKwh,
    metric,
    overview.totalKwh,
    overview.hiddenBackgroundKwh,
    hideBackgroundSystem,
    effectiveRateVndPerKwh,
  ]);

  // Exact-sum rounded VND & percentage allocations for sibling category rows so right-side items
  // ALWAYS sum cleanly to the donut center readout (no 579,9 != 581 rounding drift).
  const { categoryDisplayCostById, categoryDisplayPctById } = useMemo(() => {
    const costMap = new Map<AppCategoryId, number>();
    const pctMap = new Map<AppCategoryId, number>();
    const cats = overview.categories;
    if (cats.length === 0) {
      return { categoryDisplayCostById: costMap, categoryDisplayPctById: pctMap };
    }
    if (overview.totalCostVnd >= 10) {
      const allocCosts = allocateLargestRemainder(
        cats.map((c) => c.costVnd),
        Math.round(overview.totalCostVnd)
      );
      cats.forEach((c, i) => costMap.set(c.id, allocCosts[i]));
    }
    if (cats.every((c) => c.sharePct >= 0.5)) {
      const allocPcts = allocateLargestRemainder(
        cats.map((c) => c.sharePct),
        100
      );
      cats.forEach((c, i) => pctMap.set(c.id, allocPcts[i]));
    }
    return { categoryDisplayCostById: costMap, categoryDisplayPctById: pctMap };
  }, [overview.categories, overview.totalCostVnd]);

  const heroColorClass =
    metric === 'cost'
      ? 'text-[var(--accent-cost)]'
      : metric === 'energy'
        ? 'text-[var(--accent-energy)]'
        : 'text-[var(--text-primary)]';

  const selectedCatIconName = selectedCategory
    ? getAppCategoryIconName(selectedCategory)
    : null;
  const selectedCatMeta = detail?.category?.meta ?? null;

  const bgFilterButton = (
    <ChoiceChip
      active={hideBackgroundSystem}
      onClick={onToggleHideBackgroundSystem}
      leadingIcon={hideBackgroundSystem ? 'eye.off' : 'eye'}
      title="Ẩn các tiến trình dịch vụ nền Windows (svchost, conhost, bảo mật...) để biểu đồ tập trung vào ứng dụng bạn sử dụng"
      className={
        hideBackgroundSystem
          ? ''
          : 'bg-[var(--ui-surface-subtle)] hover:bg-[var(--ui-surface-hover)]'
      }
    >
      {hideBackgroundSystem
        ? `Đang ẩn nền (${overview.hiddenBackgroundCount})`
        : 'Ẩn tiến trình nền'}
    </ChoiceChip>
  );

  return (
    <div className="space-y-4">
      {/* Contextual Top Bar: Breadcrumb / Hint + Background Filter Toggle */}
      <div className="flex flex-wrap items-center justify-between gap-2.5 border-y border-[var(--border-hairline)] py-2.5">
        {isDrilled ? (
          <div className="flex flex-wrap items-center gap-2 min-w-0">
            <Button
              size="xs"
              variant="subtle"
              leadingIcon="arrow.left"
              onClick={() => onSelectCategory(null)}
              className="bg-[var(--ui-surface-elevated)]"
            >
              Tất cả danh mục
            </Button>
            <span className="text-[var(--text-tertiary)] text-[12px]">/</span>
            <span className="inline-flex items-center gap-1.5 text-[13px] font-semibold text-[var(--text-primary)]">
              {selectedCatIconName && selectedCatMeta && (
                <UiIcon
                  name={selectedCatIconName}
                  size={15}
                  weight="fill"
                  color={selectedCatMeta.color}
                />
              )}
              <span>{selectedCatMeta?.label ?? 'Danh mục'}</span>
            </span>
            {detail?.category && (
              <span className="font-mono-num text-[11.5px] text-[var(--text-secondary)]">
                · {detail.apps.length} ứng dụng · {formatSharePct(detail.shareOfAllPct)} tổng
              </span>
            )}
          </div>
        ) : (
          <p className="text-[12px] text-[var(--text-secondary)]">
            {overview.categories.length > 0
              ? hideBackgroundSystem && overview.hiddenBackgroundCount > 0
                ? `Tổng đang tính sau khi ẩn ${overview.hiddenBackgroundCount} tiến trình nền. Nhấn danh mục để xem từng ứng dụng.`
                : 'Nhấn vào một danh mục trên biểu đồ hoặc danh sách để so sánh từng ứng dụng bên trong.'
              : `Phân bổ ứng dụng theo danh mục · ${periodLabel}`}
          </p>
        )}

        {bgFilterButton}
      </div>

      {/* Empty States */}
      {activeSlices.length === 0 ? (
        <div className="py-10 flex flex-col items-center justify-center gap-2.5 text-center">
          <p role="status" className="text-[13px] text-[var(--text-secondary)]">
            {isDrilled
              ? `Chưa có dữ liệu thuộc danh mục này trong ${periodLabel.toLowerCase()}.`
              : metric === 'time' && apps.length > 0
                ? 'Chưa ghi nhận thời gian sử dụng trực tiếp trong khoảng này.'
                : `Chưa có dữ liệu ứng dụng trong ${periodLabel.toLowerCase()}.`}
          </p>
          <div className="flex flex-wrap items-center justify-center gap-2">
            {isDrilled && (
              <Button size="sm" variant="secondary" onClick={() => onSelectCategory(null)}>
                Xem tất cả danh mục
              </Button>
            )}
            {metric === 'time' && apps.length > 0 && onSwitchToEnergy && (
              <ChoiceChip active onClick={onSwitchToEnergy}>
                Chuyển sang Điện năng
              </ChoiceChip>
            )}
            {apps.length === 0 && onResetToday && (
              <ChoiceChip active onClick={onResetToday}>
                Về hôm nay
              </ChoiceChip>
            )}
          </div>
        </div>
      ) : (
        /* Main 2-Column Interactive Donut + Synchronized List */
        <div className="grid grid-cols-1 min-[820px]:grid-cols-[276px_1fr] gap-6 items-start">
          {/* Left: Interactive Circular (Donut) Chart with Spring Hover Bloom */}
          <div className="flex flex-col items-center w-full max-w-[276px] mx-auto pt-1">
            <motion.div
              key={selectedCategory ?? 'root'}
              initial={{ opacity: 0.72, scale: 0.94 }}
              animate={{ opacity: 1, scale: 1 }}
              transition={{ duration: 0.24, ease: UI_EASE.expoOut }}
              className="relative w-[248px] h-[248px] flex items-center justify-center"
            >
              <svg
                viewBox="0 0 260 260"
                role="group"
                aria-label={
                  isDrilled
                    ? `Biểu đồ tròn danh mục ${selectedCatMeta?.label ?? ''}`
                    : 'Biểu đồ tròn ứng dụng theo danh mục'
                }
                className="w-full h-full overflow-visible select-none"
                onMouseLeave={() => setHoveredKey(null)}
              >
                {/* Subtle neutral track ring behind segments */}
                <circle
                  cx={DONUT_CENTER}
                  cy={DONUT_CENTER}
                  r={86}
                  fill="none"
                  stroke="var(--bg-subtle)"
                  strokeWidth={36}
                />

                {/* Visual Animated Slices (stable DOM order keeps spring + CSS opacity/filter buttery smooth) */}
                {activeSlices.map((slice) => (
                  <AnimatedDonutSlice
                    key={`vis-${selectedCategory ?? 'root'}-${slice.key}`}
                    slice={slice}
                    sliceCount={activeSlices.length}
                    isHovered={hoveredKey === slice.key}
                    dimmed={hoveredKey !== null && hoveredKey !== slice.key}
                  />
                ))}

                {/* Stationary Transparent Hit Targets (prevents hover jitter at inner/outer edges during bloom) */}
                {activeSlices.map((slice) => {
                  const hitPathD = computeExpandedDonutSlicePath({
                    startAngleDeg: slice.startAngleDeg,
                    endAngleDeg: slice.endAngleDeg,
                    sliceCount: activeSlices.length,
                    expandProgress: 0.25,
                  });
                  if (!hitPathD) return null;

                  const clickable = !isDrilled
                    ? Boolean(slice.categoryId)
                    : !slice.isOtherGroup && Boolean(slice.appRow);

                  const handleActivate = () => {
                    if (!isDrilled && slice.categoryId) {
                      onSelectCategory(slice.categoryId);
                    } else if (isDrilled && slice.appRow) {
                      setExpandedAppKey((prev) =>
                        prev === slice.appRow!.appKey ? null : slice.appRow!.appKey
                      );
                    }
                  };

                  const ariaVal = formatPrimaryMetric(
                    metric,
                    slice.kwh,
                    slice.costVnd,
                    slice.foregroundSec
                  );

                  return (
                    <path
                      key={`hit-${selectedCategory ?? 'root'}-${slice.key}`}
                      d={hitPathD}
                      fill="transparent"
                      fillRule="evenodd"
                      role={clickable ? 'button' : 'img'}
                      tabIndex={clickable ? 0 : undefined}
                      aria-label={`${slice.label}, ${ariaVal}, ${formatSharePct(slice.sharePct)}`}
                      onMouseEnter={() => setHoveredKey(slice.key)}
                      onFocus={() => setHoveredKey(slice.key)}
                      onBlur={() => setHoveredKey(null)}
                      onClick={clickable ? handleActivate : undefined}
                      onKeyDown={(e) => {
                        if (clickable && (e.key === 'Enter' || e.key === ' ')) {
                          e.preventDefault();
                          handleActivate();
                        }
                      }}
                      className={clickable ? 'cursor-pointer outline-none' : 'outline-none'}
                    />
                  );
                })}
              </svg>

              {/* Center Readout Inside Donut Hole */}
              <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center text-center px-9">
                <motion.div
                  key={hoveredSlice ? hoveredSlice.key : `total-${selectedCategory ?? 'root'}`}
                  initial={{ opacity: 0.7, scale: 0.96 }}
                  animate={{ opacity: 1, scale: 1 }}
                  transition={{ duration: 0.16, ease: UI_EASE.expoOut }}
                  className="flex flex-col items-center"
                >
                  <span className="text-[11px] font-medium text-[var(--text-secondary)] truncate max-w-[122px]">
                    {hoveredSlice
                      ? hoveredSlice.label
                      : isDrilled
                        ? selectedCatMeta?.label ?? 'Danh mục'
                        : metric === 'time'
                          ? 'Thời gian dùng'
                          : hideBackgroundSystem && overview.hiddenBackgroundCount > 0
                            ? 'Ứng dụng đã lọc'
                            : 'Điện ứng dụng'}
                  </span>
                  {(() => {
                    const hoveredCostVnd =
                      !isDrilled && hoveredSlice?.categoryId
                        ? categoryDisplayCostById.get(hoveredSlice.categoryId) ?? hoveredSlice.costVnd
                        : hoveredSlice?.costVnd ?? 0;
                    const hoveredPctLabel =
                      !isDrilled && hoveredSlice?.categoryId && categoryDisplayPctById.has(hoveredSlice.categoryId)
                        ? `${categoryDisplayPctById.get(hoveredSlice.categoryId)}%`
                        : hoveredSlice
                          ? formatSharePct(hoveredSlice.sharePct, activeSlices.length > 1)
                          : '';
                    return (
                      <>
                        <span
                          className={`mt-0.5 font-mono-num text-[19px] font-bold tracking-tight leading-tight whitespace-nowrap ${
                            hoveredSlice ? 'text-[var(--text-primary)]' : heroColorClass
                          }`}
                        >
                          {hoveredSlice
                            ? formatPrimaryMetric(
                                metric,
                                hoveredSlice.kwh,
                                hoveredCostVnd,
                                hoveredSlice.foregroundSec
                              )
                            : formatPrimaryMetric(metric, totalKwh, totalCostVnd, totalForegroundSec)}
                        </span>
                        <span className="mt-0.5 font-mono-num text-[11px] text-[var(--text-secondary)] truncate max-w-[124px]">
                          {hoveredSlice
                            ? `${hoveredPctLabel} · ${formatCompactCenterSub(
                                metric,
                                hoveredSlice.kwh,
                                hoveredCostVnd,
                                hoveredSlice.foregroundSec,
                                !isDrilled && hoveredSlice.categoryId === 'system' && !hideBackgroundSystem
                              )}`
                            : metric === 'cost'
                              ? `≈ ${formatChartEnergy(totalKwh)}`
                              : metric === 'energy'
                                ? `≈ ${formatVnd(totalCostVnd)}`
                                : `≈ ${formatChartEnergy(totalKwh)}`}
                        </span>
                      </>
                    );
                  })()}
                  {hoveredSlice && !isDrilled && (
                    <span className="mt-1 text-[10px] font-medium text-[var(--accent-energy)]">
                      Nhấn xem chi tiết
                    </span>
                  )}
                </motion.div>
              </div>
            </motion.div>

            {/* Complementary Metrics Summary Under Donut */}
            <div className="mt-3 w-full rounded-[10px] bg-[var(--bg-subtle)]/65 px-3 py-2 flex items-center justify-between gap-2 text-[11.5px] font-mono-num">
              <span className="text-[var(--text-secondary)] truncate">
                {formatChartEnergy(totalKwh)} · {formatVnd(totalCostVnd)}
              </span>
              <span className="text-[var(--text-primary)] font-semibold whitespace-nowrap shrink-0">
                {!isDrilled && !hideBackgroundSystem && metric !== 'time'
                  ? `${overview.categories.length} danh mục`
                  : totalForegroundSec > 0
                    ? formatDurationVi(totalForegroundSec)
                    : '0s'}
              </span>
            </div>

            {!isDrilled && reconciliation && (() => {
              const hasHiddenBg =
                hideBackgroundSystem && reconciliation.hiddenBackgroundKwh > 0.00005;
              const hasIdleCompute = reconciliation.unattributedComputeKwh > 0.0001;
              const costAlloc =
                metric === 'cost' && reconciliation.wallCostVnd >= 10
                  ? allocateLargestRemainder(
                      [
                        reconciliation.visibleAppsCostVnd,
                        hasHiddenBg ? reconciliation.hiddenBackgroundCostVnd : 0,
                        hasIdleCompute ? reconciliation.unattributedComputeCostVnd : 0,
                        reconciliation.hardwareOverheadCostVnd,
                      ],
                      Math.round(reconciliation.wallCostVnd)
                    )
                  : null;
              const idleComputePct =
                reconciliation.wallKwh > 1e-9
                  ? (reconciliation.unattributedComputeKwh / reconciliation.wallKwh) * 100
                  : 0;
              return (
                <div
                  className="mt-2 w-full rounded-[10px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/40 px-3 py-2 space-y-1 text-[11px]"
                  title="Tải động ứng dụng + CPU/GPU nền tĩnh bằng đúng mục CPU & GPU ở Tổng quan. Phần còn lại là Màn hình, Ngoại vi và Hệ thống (bo mạch, RAM, SSD, quạt, hao hụt PSU, chế độ ngủ)."
                >
                  <div className="flex items-center justify-between gap-2 text-[var(--text-secondary)]">
                    <span className="truncate">
                      {hasHiddenBg ? 'Ứng dụng hiển thị' : 'Tải động ứng dụng'}
                    </span>
                    <span className="font-mono-num text-[var(--text-primary)] whitespace-nowrap">
                      {metric === 'cost'
                        ? formatVnd(costAlloc ? costAlloc[0] : reconciliation.visibleAppsCostVnd)
                        : formatChartEnergy(reconciliation.visibleAppsKwh)}
                      {!hasHiddenBg && ` · ${formatSharePct(reconciliation.appsSharePct)}`}
                    </span>
                  </div>
                  {hasHiddenBg && (
                    <div className="flex items-center justify-between gap-2 text-[var(--text-secondary)]">
                      <span className="truncate">Tiến trình nền đã ẩn</span>
                      <span className="font-mono-num text-[var(--text-secondary)] whitespace-nowrap">
                        {metric === 'cost'
                          ? formatVnd(costAlloc ? costAlloc[1] : reconciliation.hiddenBackgroundCostVnd)
                          : formatChartEnergy(reconciliation.hiddenBackgroundKwh)}
                      </span>
                    </div>
                  )}
                  {hasIdleCompute && (
                    <div className="flex items-center justify-between gap-2 text-[var(--text-secondary)]">
                      <span className="truncate">CPU/GPU nền tĩnh</span>
                      <span className="font-mono-num text-[var(--text-secondary)] whitespace-nowrap">
                        {metric === 'cost'
                          ? formatVnd(costAlloc ? costAlloc[2] : reconciliation.unattributedComputeCostVnd)
                          : formatChartEnergy(reconciliation.unattributedComputeKwh)}
                        {` · ${formatSharePct(idleComputePct)}`}
                      </span>
                    </div>
                  )}
                  <div className="flex items-center justify-between gap-2 text-[var(--text-secondary)]">
                    <span className="truncate">
                      {hasIdleCompute ? 'Màn hình, ngoại vi & hệ thống' : 'Màn hình, hệ thống & nền'}
                    </span>
                    <span className="font-mono-num text-[var(--text-secondary)] whitespace-nowrap">
                      {metric === 'cost'
                        ? formatVnd(
                            costAlloc
                              ? costAlloc[3]
                              : hasIdleCompute
                                ? reconciliation.hardwareOverheadCostVnd
                                : reconciliation.overheadCostVnd
                          )
                        : formatChartEnergy(
                            hasIdleCompute
                              ? reconciliation.hardwareOverheadKwh
                              : reconciliation.overheadKwh
                          )}
                    </span>
                  </div>
                  <div className="pt-1 border-t border-[var(--border-hairline)] flex items-center justify-between gap-2 font-semibold text-[var(--text-primary)]">
                    <span className="truncate">Tổng cả máy</span>
                    <span className="font-mono-num whitespace-nowrap">
                      {metric === 'cost'
                        ? `${formatVnd(reconciliation.wallCostVnd)} · ${formatChartEnergy(reconciliation.wallKwh)}`
                        : `${formatChartEnergy(reconciliation.wallKwh)} · ${formatVnd(reconciliation.wallCostVnd)}`}
                    </span>
                  </div>
                  {onOpenHardware && (
                    <button
                      type="button"
                      onClick={onOpenHardware}
                      className="pt-1 w-full flex items-center justify-between text-[10.5px] font-medium text-[var(--accent-energy)] hover:underline cursor-pointer"
                    >
                      <span>Xem chi tiết Màn hình, Ngoại vi &amp; Hệ thống</span>
                      <span>Phần cứng →</span>
                    </button>
                  )}
                </div>
              );
            })()}
          </div>

          {/* Right: Synchronized Category Breakdown OR Drilled-In App Comparison List */}
          <div className="min-w-0">
            {!isDrilled ? (
              <div className="divide-y divide-[var(--border-hairline)]">
                {overview.categories.map((cat) => {
                  const iconName = getAppCategoryIconName(cat.id);
                  const isHovered = hoveredKey === cat.id;
                  const topAppVal = cat.topApp ? getAppMetricValue(cat.topApp, metric) : 0;
                  const topAppShare =
                    cat.topApp && cat.metricValue > 0 ? (topAppVal / cat.metricValue) * 100 : 0;
                  const hasOtherPositiveInGroup =
                    cat.appCount > 1 && cat.metricValue - topAppVal > 1e-9;
                  const displayCostVnd = categoryDisplayCostById.get(cat.id) ?? cat.costVnd;
                  const displaySharePctLabel = categoryDisplayPctById.has(cat.id)
                    ? `${categoryDisplayPctById.get(cat.id)}%`
                    : formatSharePct(cat.sharePct, overview.categories.length > 1);

                  return (
                    <button
                      key={cat.id}
                      type="button"
                      onMouseEnter={() => setHoveredKey(cat.id)}
                      onMouseLeave={() => setHoveredKey(null)}
                      onFocus={() => setHoveredKey(cat.id)}
                      onBlur={() => setHoveredKey(null)}
                      onClick={() => onSelectCategory(cat.id)}
                      className={`w-full flex items-center gap-3 px-2.5 py-2.5 rounded-[10px] text-left transition-colors cursor-pointer ${
                        isHovered ? 'bg-[var(--bg-hover)]' : 'hover:bg-[var(--bg-hover)]'
                      }`}
                    >
                      <IconBadge
                        icon={iconName}
                        accent={cat.meta.color}
                        size="lg"
                        tintPercent={15}
                        className="transition-transform duration-200"
                        style={{ transform: isHovered ? 'scale(1.07)' : 'scale(1)' }}
                      />

                      <div className="flex-1 min-w-0">
                        <div className="flex items-center gap-2 min-w-0">
                          <span
                            className="text-[13.5px] font-semibold text-[var(--text-primary)] truncate"
                            title={cat.meta.label}
                          >
                            {cat.meta.label}
                          </span>
                          <span className="text-[11px] text-[var(--text-tertiary)] whitespace-nowrap shrink-0">
                            {cat.appCount} ứng dụng
                          </span>
                        </div>
                        {cat.topApp && (
                          <div
                            className="flex items-center gap-1 text-[11.5px] text-[var(--text-secondary)] mt-0.5 min-w-0"
                            title={
                              cat.appCount === 1
                                ? `Chỉ có ${cat.topApp.name}`
                                : `Nhiều nhất: ${cat.topApp.name} · ${formatSharePct(topAppShare, hasOtherPositiveInGroup)} trong nhóm`
                            }
                          >
                            {cat.appCount === 1 ? (
                              <span className="truncate">
                                Chỉ có{' '}
                                <span className="font-medium text-[var(--text-primary)]">
                                  {cat.topApp.name}
                                </span>
                              </span>
                            ) : (
                              <>
                                <span className="truncate">
                                  Nhiều nhất:{' '}
                                  <span className="font-medium text-[var(--text-primary)]">
                                    {cat.topApp.name}
                                  </span>
                                </span>
                                <span className="font-mono-num text-[var(--text-tertiary)] whitespace-nowrap shrink-0">
                                  · {formatSharePct(topAppShare, hasOtherPositiveInGroup)} nhóm
                                </span>
                              </>
                            )}
                          </div>
                        )}
                        <div className="mt-1.5 flex items-center gap-2">
                          <ProgressBar
                            value={cat.sharePct}
                            color={cat.meta.color}
                            size="xs"
                            className="flex-1 min-w-[44px]"
                          />
                          <span className="font-mono-num text-[11px] text-[var(--text-secondary)] min-w-[54px] text-right shrink-0 whitespace-nowrap">
                            {displaySharePctLabel} tổng
                          </span>
                        </div>
                      </div>

                      <div className="shrink-0 text-right min-w-[96px] @[520px]:w-[126px]">
                        <div className="font-mono-num text-[13.5px] font-semibold text-[var(--text-primary)] whitespace-nowrap">
                          {formatPrimaryMetric(metric, cat.kwh, displayCostVnd, cat.foregroundSec)}
                        </div>
                        <div className="font-mono-num text-[11px] text-[var(--text-secondary)] truncate">
                          {formatSecondaryMetric(
                            metric,
                            cat.kwh,
                            displayCostVnd,
                            cat.foregroundSec,
                            cat.id === 'system' && !hideBackgroundSystem
                          )}
                        </div>
                      </div>

                      <UiIcon
                        name="caret.right"
                        size={14}
                        weight="bold"
                        className="text-[var(--text-tertiary)] transition-transform duration-150"
                        style={{ transform: isHovered ? 'translateX(2px)' : 'translateX(0)' }}
                      />
                    </button>
                  );
                })}
              </div>
            ) : (
              /* Level 2: Individual Apps Inside Selected Category */
              <div className="max-h-[396px] overflow-y-auto ios-scroll pr-1 divide-y divide-[var(--border-hairline)]">
                {(detail?.apps ?? []).map((app) => {
                  const appVal = getAppMetricValue(app, metric);
                  const appShare = totalMetricValue > 0 ? (appVal / totalMetricValue) * 100 : 0;
                  const sliceColor = sliceColorByAppKey.get(app.appKey) ?? 'var(--app-cat-other)';
                  const hoverTargetKey = sliceColorByAppKey.has(app.appKey)
                    ? app.appKey
                    : '__other__';
                  const isRowHovered = hoveredKey === hoverTargetKey;
                  const isExpanded = expandedAppKey === app.appKey;
                  const cpuGpuTotal = app.cpuKwh + app.gpuKwh;
                  const cpuFrac =
                    cpuGpuTotal > 0 ? Math.round((app.cpuKwh / cpuGpuTotal) * 100) : null;

                  return (
                    <div key={app.appKey} className="py-1">
                      <button
                        type="button"
                        aria-expanded={isExpanded}
                        onMouseEnter={() => setHoveredKey(hoverTargetKey)}
                        onMouseLeave={() => setHoveredKey(null)}
                        onFocus={() => setHoveredKey(hoverTargetKey)}
                        onBlur={() => setHoveredKey(null)}
                        onClick={() => setExpandedAppKey(isExpanded ? null : app.appKey)}
                        className={`w-full flex items-center gap-2.5 px-2 py-2 rounded-[10px] text-left transition-colors cursor-pointer ${
                          isRowHovered ? 'bg-[var(--bg-hover)]' : 'hover:bg-[var(--bg-hover)]'
                        }`}
                      >
                        <span
                          className="h-2.5 w-2.5 rounded-full shrink-0 transition-transform duration-150"
                          style={{
                            backgroundColor: sliceColor,
                            transform: isRowHovered ? 'scale(1.3)' : 'scale(1)',
                          }}
                        />
                        <AppIcon src={app.iconBase64} />

                        <span className="flex-1 min-w-0">
                          <span className="flex items-center gap-2 min-w-0">
                            <span className="truncate text-[13px] font-medium text-[var(--text-primary)]" title={app.name}>
                              {app.name}
                            </span>
                            {app.isForeground && (
                              <span className="shrink-0 text-[11px] text-[var(--accent-cost)]">
                                Đang dùng
                              </span>
                            )}
                            {app.liveWatts >= 1 && (
                              <span className="hidden @[500px]:inline font-mono-num whitespace-nowrap text-[11px] text-[var(--text-secondary)] shrink-0">
                                {formatWatts(app.liveWatts, 1)}
                              </span>
                            )}
                          </span>
                          <span className="mt-1 flex items-center gap-2">
                            <ProgressBar
                              value={appShare}
                              color={sliceColor}
                              size="xs"
                              className="flex-1 min-w-[40px]"
                            />
                            <span className="font-mono-num text-[11px] text-[var(--text-secondary)] min-w-[36px] text-right shrink-0 whitespace-nowrap">
                              {formatSharePct(appShare)}
                            </span>
                          </span>
                        </span>

                        <span className="shrink-0 min-w-[92px] @[520px]:w-[122px] text-right">
                          <span className="block font-mono-num text-[13px] font-semibold text-[var(--text-primary)] whitespace-nowrap">
                            {formatPrimaryMetric(metric, app.kwh, app.costVnd, app.foregroundSec)}
                          </span>
                          <span className="block font-mono-num text-[11px] text-[var(--text-secondary)] truncate">
                            {formatSecondaryMetric(metric, app.kwh, app.costVnd, app.foregroundSec)}
                          </span>
                        </span>

                        <UiIcon
                          name="caret.down"
                          size={13}
                          rotate={isExpanded ? 180 : 0}
                          className="text-[var(--text-tertiary)]"
                        />
                      </button>

                      <Collapsible open={isExpanded}>
                        <div className="my-1 ml-5 rounded-lg bg-[var(--bg-subtle)]/65 p-3 text-[12px]">
                          <dl className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                            <div>
                              <dt className="text-[var(--text-secondary)]">Trung bình / Đỉnh</dt>
                              <dd className="font-mono-num">
                                {formatWatts(app.avgWatts)} / {formatWatts(app.peakWatts)}
                              </dd>
                            </div>
                            <div>
                              <dt className="text-[var(--text-secondary)]">Tỷ lệ CPU / GPU</dt>
                              <dd className="font-mono-num">
                                {cpuFrac === null
                                  ? 'Chưa có dữ liệu'
                                  : `${cpuFrac}% / ${100 - cpuFrac}%`}
                              </dd>
                            </div>
                            <div>
                              <dt className="text-[var(--text-secondary)]">Sử dụng / Chạy nền</dt>
                              <dd className="font-mono-num">
                                {formatDurationVi(app.foregroundSec)} /{' '}
                                {formatDurationVi(app.backgroundSec)}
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
                          <div className="mt-2 pt-2 border-t border-[var(--border-hairline)] flex flex-wrap gap-x-3 gap-y-1 justify-between text-[11px] text-[var(--text-secondary)]">
                            <span className="font-mono-num break-all select-text">
                              {app.exeName}
                            </span>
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
            )}
          </div>
        </div>
      )}
    </div>
  );
});
