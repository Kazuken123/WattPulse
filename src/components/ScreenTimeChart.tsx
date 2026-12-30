import { memo, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import type { CategoryWatts } from '../types/telemetry';
import { formatKwh, formatVnd, formatWatts } from '../lib/format';
import { UI_DURATION, UI_EASE, UI_SPRING } from '../ui';

export type MetricMode = 'energy' | 'cost';

export interface ChartBarDatum {
  key: string;
  label: string;
  subLabel?: string;
  fullTitle: string;
  kwh: number;
  costVnd: number;
  avgWatts: number;
  peakWatts: number;
  activeSec: number;
  categoryKwh: CategoryWatts;
  categoryCostVnd: CategoryWatts;
  isCurrent?: boolean;
  clickable?: boolean;
}

export type ChartUnitKind = 'kwh' | 'watts';

export function getChartBarValue(
  bar: Pick<ChartBarDatum, 'kwh' | 'costVnd' | 'avgWatts'>,
  metricMode: MetricMode,
  unitKind: ChartUnitKind
): number {
  return metricMode === 'cost' ? bar.costVnd : unitKind === 'watts' ? bar.avgWatts : bar.kwh;
}

export function hasChartBarData(
  bar: Pick<ChartBarDatum, 'label' | 'kwh' | 'costVnd' | 'avgWatts'>,
  metricMode: MetricMode,
  unitKind: ChartUnitKind
): boolean {
  if (!bar.label) return false;
  return getChartBarValue(bar, metricMode, unitKind) > 0;
}

export function findDefaultInteractiveBarIndex(
  data: ChartBarDatum[],
  metricMode: MetricMode,
  unitKind: ChartUnitKind,
  selectedBarKey?: string | null
): number {
  if (selectedBarKey) {
    const selectedIdx = data.findIndex(
      (b) => b.key === selectedBarKey && hasChartBarData(b, metricMode, unitKind)
    );
    if (selectedIdx >= 0) return selectedIdx;
  }
  const currentIdx = data.findIndex(
    (b) => b.isCurrent && hasChartBarData(b, metricMode, unitKind)
  );
  if (currentIdx >= 0) return currentIdx;
  return data.findIndex((b) => hasChartBarData(b, metricMode, unitKind));
}

export function findNextInteractiveBarIndex(
  data: ChartBarDatum[],
  metricMode: MetricMode,
  unitKind: ChartUnitKind,
  currentIdx: number,
  action: 'prev' | 'next' | 'first' | 'last'
): number {
  const interactiveIndices: number[] = [];
  for (let i = 0; i < data.length; i++) {
    if (hasChartBarData(data[i], metricMode, unitKind)) {
      interactiveIndices.push(i);
    }
  }
  if (interactiveIndices.length === 0) return -1;
  if (action === 'first') return interactiveIndices[0];
  if (action === 'last') return interactiveIndices[interactiveIndices.length - 1];
  if (action === 'next') {
    const next = interactiveIndices.find((i) => i > currentIdx);
    return next ?? interactiveIndices[interactiveIndices.length - 1];
  }
  for (let i = interactiveIndices.length - 1; i >= 0; i--) {
    if (interactiveIndices[i] < currentIdx) return interactiveIndices[i];
  }
  return interactiveIndices[0];
}

interface ScreenTimeChartProps {
  data: ChartBarDatum[];
  metricMode: MetricMode;
  viewKey: string;
  averageValue: number;
  unitKind: ChartUnitKind; // hourly-live can show Watts or kWh
  onBarClick?: (bar: ChartBarDatum) => void;
  selectedBarKey?: string | null;
  onEscape?: () => void;
}

export const chartColors = (metric: MetricMode) => ({
  compute: metric === 'cost' ? '#25af7f' : 'var(--bar-compute)',
  display: 'var(--bar-display)',
  peripheral: 'var(--bar-peripheral)',
  system: 'var(--bar-system)',
});

export function computeChartYAxisScale(
  rawMax: number,
  metricMode: MetricMode,
  unitKind: ChartUnitKind
): { maxVal: number; yTicks: [number, number, number] } {
  let ceil = Math.max(0, rawMax) * 1.22;
  if (ceil <= 0) {
    ceil = metricMode === 'cost' ? 100 : unitKind === 'watts' ? 160 : 0.04;
  } else if (metricMode === 'cost') {
    const step =
      ceil > 5000 ? 1000 : ceil > 1000 ? 200 : ceil > 200 ? 40 : ceil > 40 ? 10 : ceil > 10 ? 4 : 2;
    ceil = Math.ceil(ceil / step) * step;
  } else if (unitKind === 'watts') {
    const step = ceil > 2000 ? 400 : ceil > 1000 ? 200 : ceil > 200 ? 40 : 20;
    ceil = Math.ceil(ceil / step) * step;
  } else {
    // Even-halvable kWh steps so the middle tick (ceil / 2) is ALWAYS exact to displayed precision
    // (e.g. 0,24 / 0,12 kWh instead of 0,25 / 0,13 kWh).
    const step =
      ceil > 2
        ? 0.4
        : ceil > 0.5
          ? 0.2
          : ceil > 0.1
            ? 0.04
            : ceil > 0.02
              ? 0.02
              : ceil > 0.004
                ? 0.004
                : 0.002;
    ceil = Math.ceil(ceil / step) * step;
  }
  const cleanCeil = Math.round(ceil * 10000) / 10000;
  return {
    maxVal: cleanCeil,
    yTicks: [0, Math.round(cleanCeil * 5000) / 10000, cleanCeil],
  };
}

export const ScreenTimeChart = memo(function ScreenTimeChart({
  data,
  metricMode,
  viewKey,
  averageValue,
  unitKind,
  onBarClick,
  selectedBarKey,
  onEscape,
}: ScreenTimeChartProps) {
  const [hoveredIdx, setHoveredIdx] = useState<number | null>(null);
  const [focusedIdx, setFocusedIdx] = useState<number | null>(null);
  const [tooltipPos, setTooltipPos] = useState<{
    left: number;
    bottom: number;
    arrowLeft: number;
  } | null>(null);
  const wrapperRef = useRef<HTMLDivElement | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const barRefs = useRef<Array<SVGGElement | null>>([]);

  const colors = chartColors(metricMode);
  const [svgWidth, setSvgWidth] = useState(760);
  useLayoutEffect(() => {
    const el = wrapperRef.current;
    if (!el) return;
    const resize = () => {
      setSvgWidth(Math.max(320, el.clientWidth));
      setHoveredIdx(null);
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const { maxVal, yTicks } = useMemo(() => {
    const vals = data.map((d) => getChartBarValue(d, metricMode, unitKind));
    const rawMax = Math.max(...vals, averageValue, 0);
    return computeChartYAxisScale(rawMax, metricMode, unitKind);
  }, [data, metricMode, averageValue, unitKind]);

  const formatAxisVal = (v: number): string => {
    if (v <= 0) return '0';
    if (metricMode === 'cost') {
      if (v >= 1000) return `${(v / 1000).toFixed(v >= 10000 ? 0 : 1).replace('.', ',')}k ₫`;
      return `${Math.round(v)} ₫`;
    }
    if (unitKind === 'watts') return formatWatts(v, 0);
    if (v < 0.01) return `${(v * 1000).toFixed(1).replace('.', ',')} Wh`;
    if (v < 0.1) return `${Math.round(v * 1000)} Wh`;
    return `${v.toFixed(v >= 2 ? 1 : 2).replace('.', ',')} kWh`;
  };

  const chartHeight = 196;
  const chartTop = 16;
  const chartBottom = chartTop + chartHeight;
  const svgHeight = 242;
  const plotLeft = 14;
  const plotRight = svgWidth - 83;
  const plotWidth = plotRight - plotLeft;

  const count = Math.max(1, data.length);
  const slotWidth = plotWidth / count;
  const barWidth = Math.max(6, Math.min(34, slotWidth * (count > 20 ? 0.62 : 0.44)));

  const avgY = chartBottom - Math.min(1, averageValue / maxVal) * chartHeight;

  const hoveredItem =
    hoveredIdx !== null &&
    data[hoveredIdx] &&
    hasChartBarData(data[hoveredIdx], metricMode, unitKind)
      ? data[hoveredIdx]
      : null;
  const effectiveHoveredIdx = hoveredItem ? hoveredIdx : null;
  const TOOLTIP_WIDTH = 316;

  const handleClearHover = () => {
    setHoveredIdx(null);
    setTooltipPos(null);
  };

  const handleBarHover = (idx: number) => {
    const bar = data[idx];
    if (!bar || !hasChartBarData(bar, metricMode, unitKind)) {
      handleClearHover();
      return;
    }
    setHoveredIdx(idx);
    const svg = svgRef.current;
    const wrapper = wrapperRef.current;
    if (!svg || !wrapper) return;

    const totalVal = getChartBarValue(bar, metricMode, unitKind);
    const totalH = totalVal > 0 ? Math.max(4, (totalVal / maxVal) * chartHeight) : 0;
    const cx = plotLeft + idx * slotWidth + slotWidth / 2;
    const barTopY = chartBottom - totalH;

    const wrapRect = wrapper.getBoundingClientRect();
    const ctm = svg.getScreenCTM();
    let anchorX = (cx / svgWidth) * wrapRect.width;
    let anchorY = (barTopY / svgHeight) * wrapRect.height;

    if (ctm) {
      const pt = svg.createSVGPoint();
      pt.x = cx;
      pt.y = barTopY;
      const screenPt = pt.matrixTransform(ctm);
      anchorX = screenPt.x - wrapRect.left;
      anchorY = screenPt.y - wrapRect.top;
    }

    const clampedLeft = Math.max(
      4,
      Math.min(wrapRect.width - TOOLTIP_WIDTH - 4, anchorX - TOOLTIP_WIDTH / 2)
    );
    const arrowLeft = Math.max(18, Math.min(TOOLTIP_WIDTH - 18, anchorX - clampedLeft));
    // Anchor bottom of tooltip strictly 12px ABOVE the top edge of the hovered bar!
    const bottomPx = Math.max(24, wrapRect.height - anchorY + 12);

    setTooltipPos({
      left: Math.round(clampedLeft),
      bottom: Math.round(bottomPx),
      arrowLeft: Math.round(arrowLeft),
    });
  };

  const defaultTabIdx = useMemo(
    () => findDefaultInteractiveBarIndex(data, metricMode, unitKind, selectedBarKey),
    [data, metricMode, unitKind, selectedBarKey]
  );

  const activeTabIdx =
    focusedIdx !== null &&
    focusedIdx >= 0 &&
    focusedIdx < data.length &&
    hasChartBarData(data[focusedIdx], metricMode, unitKind)
      ? focusedIdx
      : defaultTabIdx;

  const focusBarAt = (nextIdx: number) => {
    if (nextIdx < 0 || nextIdx >= data.length) return;
    setFocusedIdx(nextIdx);
    barRefs.current[nextIdx]?.focus({ preventScroll: true });
    handleBarHover(nextIdx);
  };

  return (
    <div ref={wrapperRef} className="relative w-full select-none">
      {/* Floating interactive popover anchored strictly ABOVE the hovered bar's actual height */}
      <AnimatePresence>
        {hoveredItem && tooltipPos && (
          <motion.div
            key="chart-tooltip"
            initial={{ opacity: 0, scale: 0.96, left: tooltipPos.left, bottom: tooltipPos.bottom - 4 }}
            animate={{ opacity: 1, scale: 1, left: tooltipPos.left, bottom: tooltipPos.bottom }}
            exit={{ opacity: 0, scale: 0.96 }}
            transition={{
              opacity: { duration: 0.14 },
              scale: { duration: 0.14 },
              left: UI_SPRING.tooltip,
              bottom: UI_SPRING.tooltip,
            }}
            className="pointer-events-none absolute z-30 rounded-[14px] border border-[var(--border-strong)] bg-[var(--bg-elevated)]/96 px-3.5 py-2.5 shadow-2xl"
            style={{ width: TOOLTIP_WIDTH }}
          >
            <div className="flex items-center justify-between gap-3">
              <span className="text-[11px] font-semibold text-[var(--text-secondary)] truncate">
                {hoveredItem.fullTitle}
              </span>
              {hoveredItem.avgWatts > 0 && (
                <span className="font-mono-num text-[11px] text-[var(--text-tertiary)] whitespace-nowrap shrink-0">
                  TB {formatWatts(hoveredItem.avgWatts, 0)}
                </span>
              )}
            </div>
            <div className="mt-1 flex items-baseline justify-between gap-3">
              <span
                className="font-mono-num text-[16px] font-bold tracking-tight whitespace-nowrap"
                style={{
                  color: metricMode === 'cost' ? 'var(--accent-cost)' : 'var(--accent-energy)',
                }}
              >
                {metricMode === 'cost'
                  ? formatVnd(hoveredItem.costVnd)
                  : unitKind === 'watts'
                    ? formatWatts(hoveredItem.avgWatts, 1)
                    : formatKwh(hoveredItem.kwh, true)}
              </span>
              <span className="font-mono-num text-[11px] text-[var(--text-secondary)] whitespace-nowrap">
                {metricMode === 'cost'
                  ? formatKwh(hoveredItem.kwh, true)
                  : formatVnd(hoveredItem.costVnd)}
              </span>
            </div>
            <div className="mt-2 grid grid-cols-2 gap-x-4 gap-y-1 border-t border-[var(--border-hairline)] pt-1.5 text-[10.5px]">
              <div className="flex items-center justify-between gap-1.5">
                <span className="flex items-center gap-1 text-[var(--text-secondary)] whitespace-nowrap">
                  <span className="h-1.5 w-1.5 rounded-full shrink-0" style={{ background: colors.compute }} />
                  CPU/GPU
                </span>
                <span className="font-mono-num text-[var(--text-primary)] whitespace-nowrap">
                  {metricMode === 'cost'
                    ? formatVnd(hoveredItem.categoryCostVnd.compute)
                    : formatKwh(hoveredItem.categoryKwh.compute, true)}
                </span>
              </div>
              <div className="flex items-center justify-between gap-1.5">
                <span className="flex items-center gap-1 text-[var(--text-secondary)] whitespace-nowrap">
                  <span className="h-1.5 w-1.5 rounded-full shrink-0" style={{ background: colors.display }} />
                  Màn hình
                </span>
                <span className="font-mono-num text-[var(--text-primary)] whitespace-nowrap">
                  {metricMode === 'cost'
                    ? formatVnd(hoveredItem.categoryCostVnd.display)
                    : formatKwh(hoveredItem.categoryKwh.display, true)}
                </span>
              </div>
              <div className="flex items-center justify-between gap-1.5">
                <span className="flex items-center gap-1 text-[var(--text-secondary)] whitespace-nowrap">
                  <span className="h-1.5 w-1.5 rounded-full shrink-0" style={{ background: colors.peripheral }} />
                  Ngoại vi
                </span>
                <span className="font-mono-num text-[var(--text-primary)] whitespace-nowrap">
                  {metricMode === 'cost'
                    ? formatVnd(hoveredItem.categoryCostVnd.peripheral)
                    : formatKwh(hoveredItem.categoryKwh.peripheral, true)}
                </span>
              </div>
              <div className="flex items-center justify-between gap-1.5">
                <span className="flex items-center gap-1 text-[var(--text-secondary)] whitespace-nowrap">
                  <span className="h-1.5 w-1.5 rounded-full shrink-0" style={{ background: colors.system }} />
                  Hệ thống
                </span>
                <span className="font-mono-num text-[var(--text-primary)] whitespace-nowrap">
                  {metricMode === 'cost'
                    ? formatVnd(hoveredItem.categoryCostVnd.system)
                    : formatKwh(hoveredItem.categoryKwh.system, true)}
                </span>
              </div>
            </div>

            {/* Downward pointer caret anchored directly above the hovered bar's horizontal center */}
            <div
              className="absolute -bottom-[6px] h-3 w-3 rotate-45 border-r border-b border-[var(--border-strong)] bg-[var(--bg-elevated)]"
              style={{ left: tooltipPos.arrowLeft - 6 }}
            />
          </motion.div>
        )}
      </AnimatePresence>

      <svg
        ref={svgRef}
        viewBox={`0 0 ${svgWidth} ${svgHeight}`}
        aria-label="Biểu đồ tiêu thụ" role="group" className="w-full h-[242px] overflow-visible"
        onMouseLeave={handleClearHover}
        onMouseMove={e => { if (e.target === e.currentTarget) handleClearHover(); }}
      >
        {/* Horizontal dashed grid lines (iOS Screen Time signature; hides ticks colliding with TB badge) */}
        {yTicks.map((tick, idx) => {
          const y = chartBottom - (tick / maxVal) * chartHeight;
          const collidesWithAvg = averageValue > 0 && Math.abs(y - avgY) < 17;
          return (
            <g key={idx}>
              <line
                x1={plotLeft}
                x2={plotRight}
                y1={y}
                y2={y}
                stroke={collidesWithAvg && idx !== 0 ? 'transparent' : 'var(--border-hairline)'}
                strokeWidth="1"
                strokeDasharray={idx === 0 ? undefined : '3 4'}
              />
              {!collidesWithAvg && (
                <text
                  x={plotRight + 10}
                  y={y + 4}
                  fill="var(--text-tertiary)"
                  fontSize="11.5"
                  className="font-mono-num"
                >
                  {formatAxisVal(tick)}
                </text>
              )}
            </g>
          );
        })}

        {/* Vertical guide dividers for 24h view (0h, 6h, 12h, 18h) */}
        {count === 24 && unitKind !== 'watts' &&
          [0, 6, 12, 18].map((h) => {
            const x = plotLeft + h * slotWidth;
            return (
              <line
                key={h}
                x1={x}
                x2={x}
                y1={chartTop}
                y2={chartBottom + 4}
                stroke="var(--border-hairline)"
                strokeWidth="1"
                strokeDasharray="2 4"
              />
            );
          })}

        {/* Stacked animated bars */}
        {data.map((bar, idx) => {
          const cx = plotLeft + idx * slotWidth + slotWidth / 2;
          const bx = cx - barWidth / 2;
          const hasData = hasChartBarData(bar, metricMode, unitKind);
          const totalVal = getChartBarValue(bar, metricMode, unitKind);

          const rawTotalH = totalVal > 0 ? Math.max(4, (totalVal / maxVal) * chartHeight) : 0;
          // Snap to 0.5px so tiny 0.00004 kWh 1-second ticks do NOT restart 120 Framer Motion SVG loops every second!
          const totalH = Math.round(rawTotalH * 2) / 2;

          const catSource = metricMode === 'cost' ? bar.categoryCostVnd : bar.categoryKwh;
          const catSum =
            catSource.compute + catSource.display + catSource.peripheral + catSource.system;

          const segments: Array<{ key: keyof CategoryWatts; h: number; y: number; color: string }> = [];
          if (totalH > 0) {
            const order: Array<keyof CategoryWatts> = ['compute', 'display', 'peripheral', 'system'];
            let cursorY = chartBottom;
            for (const k of order) {
              const frac = catSum > 0 ? catSource[k] / catSum : k === 'compute' ? 1 : 0;
              const segH = Math.round(totalH * frac * 2) / 2;
              if (segH >= 0.5) {
                cursorY -= segH;
                segments.push({ key: k, h: segH, y: cursorY, color: colors[k] });
              }
            }
          }

          const isHovered = effectiveHoveredIdx === idx;
          const isSelected = selectedBarKey === bar.key;
          const dimmed = effectiveHoveredIdx !== null && !isHovered;

          const labelStep = unitKind === 'watts' ? Math.max(1, Math.ceil(count / 7)) :
            count === 24 ? 3 : count <= 10 ? 1 : 5;
          const showXLabel = unitKind === 'watts'
            ? Boolean(bar.label) && (count - idx - 1) % labelStep === 0
            : count >= 28
              ? idx === 0 || idx === count - 1 || ((idx + 1) % labelStep === 0 && idx < count - 2)
              : idx % labelStep === 0;

          const clipId = `bar-clip-${viewKey}-${idx}`;
          const activateBar = () => {
            handleClearHover();
            onBarClick?.(bar);
          };

          return (
            <g
              key={`${viewKey}-${bar.key}`}
              ref={(el) => {
                barRefs.current[idx] = el;
              }}
              className={hasData && bar.clickable ? 'cursor-pointer outline-none' : 'cursor-default outline-none'}
              role={hasData ? (bar.clickable ? 'button' : 'img') : undefined}
              aria-label={hasData ? `${bar.fullTitle}, ${formatKwh(bar.kwh, true)}, ${formatVnd(bar.costVnd)}` : undefined}
              aria-pressed={hasData && bar.clickable ? isSelected : undefined}
              tabIndex={hasData && idx === activeTabIdx ? 0 : -1}
              onFocus={
                hasData
                  ? () => {
                      setFocusedIdx(idx);
                      handleBarHover(idx);
                    }
                  : undefined
              }
              onBlur={hasData ? () => { setFocusedIdx(null); handleClearHover(); } : undefined}
              onKeyDown={
                hasData
                  ? (e) => {
                      if (e.key === 'Escape') {
                        handleClearHover();
                        onEscape?.();
                      } else if (e.key === 'ArrowRight') {
                        e.preventDefault();
                        focusBarAt(findNextInteractiveBarIndex(data, metricMode, unitKind, idx, 'next'));
                      } else if (e.key === 'ArrowLeft') {
                        e.preventDefault();
                        focusBarAt(findNextInteractiveBarIndex(data, metricMode, unitKind, idx, 'prev'));
                      } else if (e.key === 'Home') {
                        e.preventDefault();
                        focusBarAt(findNextInteractiveBarIndex(data, metricMode, unitKind, idx, 'first'));
                      } else if (e.key === 'End') {
                        e.preventDefault();
                        focusBarAt(findNextInteractiveBarIndex(data, metricMode, unitKind, idx, 'last'));
                      } else if (bar.clickable && (e.key === 'Enter' || e.key === ' ')) {
                        e.preventDefault();
                        activateBar();
                      }
                    }
                  : undefined
              }
              onMouseEnter={() => (hasData ? handleBarHover(idx) : handleClearHover())}
              onClick={hasData && bar.clickable ? activateBar : undefined}
            >
              {/* Hover column backdrop */}
              <rect
                x={plotLeft + idx * slotWidth}
                y={chartTop}
                width={slotWidth}
                height={chartHeight}
                fill={
                  isHovered || isSelected
                    ? metricMode === 'cost'
                      ? 'color-mix(in srgb, var(--accent-cost) 10%, transparent)'
                      : 'color-mix(in srgb, var(--accent-energy) 10%, transparent)'
                    : 'transparent'
                }
              />

              {focusedIdx === idx && (
                <rect x={plotLeft + idx * slotWidth + 1} y={chartTop + 1}
                  width={Math.max(0, slotWidth - 2)} height={chartHeight - 2} rx={3}
                  fill="none" stroke="var(--text-primary)" strokeWidth={2} pointerEvents="none" />
              )}

              {/* Subtle empty track indicator for current active hour/day */}
              {bar.isCurrent && totalH === 0 && (
                <rect
                  x={bx}
                  y={chartBottom - 4}
                  width={barWidth}
                  height={4}
                  rx={2}
                  fill="var(--border-strong)"
                />
              )}

              {/* Rounded capsule clip path for stacked bar */}
              {totalH > 0 && (
                <>
                  <defs>
                    <clipPath id={clipId}>
                      <motion.rect
                        x={bx}
                        width={barWidth}
                        rx={Math.min(4, barWidth / 2)}
                        ry={Math.min(4, barWidth / 2)}
                        initial={{ y: chartBottom, height: 0 }}
                        animate={{ y: chartBottom - totalH, height: totalH }}
                        transition={{
                          duration: UI_DURATION.chart,
                          ease: UI_EASE.expoOut,
                          delay: Math.min(idx * 0.008, 0.16),
                        }}
                      />
                    </clipPath>
                  </defs>

                  <g clipPath={`url(#${clipId})`} style={{ opacity: dimmed ? 0.45 : 1, transition: 'opacity 160ms ease' }}>
                    {segments.map((seg) => (
                      <motion.rect
                        key={seg.key}
                        x={bx}
                        width={barWidth}
                        fill={seg.color}
                        style={{ transition: 'fill 220ms ease' }}
                        initial={{ y: chartBottom, height: 0 }}
                        animate={{ y: seg.y, height: seg.h + 0.6 }}
                        transition={{
                          duration: UI_DURATION.chart,
                          ease: UI_EASE.expoOut,
                          delay: Math.min(idx * 0.008, 0.16),
                        }}
                      />
                    ))}
                  </g>
                </>
              )}

              {/* Active/selected bottom indicator dot */}
              {(bar.isCurrent || isSelected) && (
                <circle
                  cx={cx}
                  cy={chartBottom + 7}
                  r={2.5}
                  fill={metricMode === 'cost' ? 'var(--accent-cost)' : 'var(--accent-energy)'}
                />
              )}

              {/* X-axis labels */}
              {showXLabel && (
                <text
                  x={cx}
                  y={chartBottom + 22}
                  textAnchor={idx === 0 && unitKind === 'watts' ? 'start' : 'middle'}
                  fill={isHovered || isSelected || bar.isCurrent ? 'var(--text-primary)' : 'var(--text-tertiary)'}
                  fontSize="11.5"
                  fontWeight={isSelected || bar.isCurrent ? '600' : '500'}
                >
                  {bar.label}
                </text>
              )}
            </g>
          );
        })}

        {/* Animated Average Dashed Reference Line (Apple iOS Screen Time signature!) */}
        {averageValue > 0 && (
          <motion.g
            initial={false}
            animate={{ y: Math.round(avgY * 2) / 2 }}
            transition={{ duration: 0.28, ease: UI_EASE.expoOut }}
            className="pointer-events-none"
          >
            <line
              x1={plotLeft}
              x2={plotRight}
              y1={0}
              y2={0}
              stroke="var(--text-tertiary)"
              strokeWidth="1"
              strokeDasharray="4 4"
              opacity={0.9}
            />
            <rect
              x={plotRight + 8}
              y={-9}
              width={26}
              height={17}
              rx={5}
              fill="var(--bg-subtle)"
            />
            <text
              x={plotRight + 21}
              y={3.5}
              textAnchor="middle"
              fill="var(--text-secondary)"
              fontSize="10"
              fontWeight="700"
            >
              TB
            </text>
          </motion.g>
        )}
      </svg>
    </div>
  );
});
