import { useEffect, useMemo, useRef, type ReactNode } from 'react';
import type { AppLiveMetric } from '../types/telemetry';
import type { MetricMode } from './ScreenTimeChart';
import { AppIcon, SegmentedControl, SurfaceCard, UiIcon } from '../ui';
import { formatVnd, formatWatts } from '../lib/format';

interface LiveRunningAppsCardProps {
  apps: AppLiveMetric[];
  appIcons: Record<string, string>;
  effectiveRateVndPerKwh: number;
  metricMode: MetricMode;
  onMetricModeChange?: (mode: MetricMode) => void;
  totalWallWatts?: number;
  compact?: boolean;
  onViewAll?: () => void;
  highlight?: ReactNode;
}

interface StickyEntry {
  app: AppLiveMetric;
  lastActiveTs: number;
}

const PRESENCE_GRACE_MS = 5000;

export function LiveRunningAppsCard({
  apps,
  appIcons,
  effectiveRateVndPerKwh,
  metricMode,
  onMetricModeChange,
  totalWallWatts,
  compact = false,
  onViewAll,
  highlight,
}: LiveRunningAppsCardProps) {
  // Preserve rank for near ties and keep briefly idle rows without retaining exited apps.
  const previous = useRef<StickyEntry[]>([]);
  const stableSorted = useMemo(() => {
    const now = Date.now();
    const prevRank = new Map(previous.current.map((entry, i) => [entry.app.appKey, i]));
    const entries: StickyEntry[] = [];
    for (const app of apps) {
      const rank = prevRank.get(app.appKey);
      const lastActiveTs = rank === undefined ? 0 : previous.current[rank].lastActiveTs;
      if (app.isForeground || app.watts >= 0.4) {
        entries.push({ app, lastActiveTs: now });
      } else if (app.watts >= 0.1 && now - lastActiveTs <= PRESENCE_GRACE_MS) {
        entries.push({ app, lastActiveTs });
      }
    }

    return entries.sort((a, b) => {
      const diff = b.app.watts - a.app.watts;
      if (Math.abs(diff) >= 0.4) return diff;
      const ra = prevRank.get(a.app.appKey) ?? Infinity;
      const rb = prevRank.get(b.app.appKey) ?? Infinity;
      return ra === rb ? diff : ra - rb;
    });
  }, [apps]);

  useEffect(() => {
    previous.current = stableSorted;
  }, [stableSorted]);

  const totalLiveW = stableSorted.reduce((acc, { app }) => acc + app.watts, 0);
  const costMode = metricMode === 'cost';
  const sensorColumns = compact ? 'hidden' : 'hidden @[680px]:grid grid-cols-3 gap-3 w-[236px] text-right shrink-0';

  return (
    <SurfaceCard padding="md" className="flex flex-col @container">
      <div className="flex flex-wrap items-center justify-between gap-3 mb-2.5">
        <div className="flex items-center gap-2.5 min-w-0">
          <h2 className="text-[15px] font-semibold tracking-tight shrink-0">Đang chạy lúc này</h2>
          {highlight}
        </div>
        <div className="flex flex-wrap items-center justify-end gap-2.5 shrink-0">
          {onMetricModeChange && (
            <SegmentedControl<MetricMode>
              id="live-apps-unit-mode"
              size="sm"
              value={metricMode}
              onChange={onMetricModeChange}
              options={[
                {
                  value: 'energy',
                  label: 'Công suất (W)',
                  icon: 'metric.energy',
                  accentColor: 'var(--accent-energy)',
                },
                {
                  value: 'cost',
                  label: 'Chi phí (₫/giờ)',
                  icon: 'metric.cost',
                  accentColor: 'var(--accent-cost)',
                },
              ]}
            />
          )}
          <span className="inline-flex items-center justify-end gap-2 whitespace-nowrap text-[12px] font-tabular text-[var(--text-secondary)] shrink-0">
            {stableSorted.length > 0 && (
              <>
                <span>{stableSorted.length} ứng dụng</span>
                <span className="h-3 w-px bg-[var(--border-strong)]" />
                <span
                  className="font-mono-num text-[12.5px] font-semibold text-[var(--text-primary)]"
                  title={
                    totalWallWatts && totalWallWatts > 0
                      ? `Tổng các ứng dụng: ${formatWatts(totalLiveW)} · Toàn máy (gồm màn hình, PSU, ngoại vi): ${formatWatts(totalWallWatts)}`
                      : undefined
                  }
                >
                  {formatWatts(totalLiveW)}
                  {totalWallWatts && totalWallWatts > 0 && (
                    <span className="font-normal text-[var(--text-tertiary)]">
                      {' '}/ {formatWatts(totalWallWatts)} toàn máy
                    </span>
                  )}
                </span>
              </>
            )}
          </span>
        </div>
      </div>

      <div className="flex items-center gap-3 text-[11.5px] text-[var(--text-secondary)] border-b border-[var(--border-hairline)] pb-2 pr-[13px]">
        <div className="flex-1 flex flex-wrap items-center gap-x-3 gap-y-1 min-w-0">
          <span className="hidden @[430px]:inline">Tỷ trọng trong tổng ứng dụng</span>
          <span className="inline-flex items-center gap-1.5">
            <span className="w-2 h-2 bg-[var(--bar-compute)] rounded-sm" />CPU
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="w-2 h-2 bg-[var(--bar-peripheral)] rounded-sm" />GPU
          </span>
        </div>
        <div className={sensorColumns}>
          <span>CPU</span><span>GPU</span><span>RAM</span>
        </div>
        <span className="w-[96px] shrink-0 text-right">{costMode ? 'Chi phí (₫/giờ)' : 'Công suất (W)'}</span>
      </div>

      <div
        tabIndex={0}
        role="region"
        aria-label="Công suất của các ứng dụng đang chạy"
        className={`${compact ? 'h-[224px]' : 'h-[312px]'} overflow-y-scroll ios-scroll pr-1.5`}
        style={{ scrollbarGutter: 'stable', overflowAnchor: 'none', contain: 'layout size' }}
      >
        {stableSorted.length === 0 ? (
          <p className="h-full flex items-center justify-center text-center text-[12.5px] text-[var(--text-secondary)]">
            Chưa ghi nhận ứng dụng tiêu thụ điện.
          </p>
        ) : (
          <ol className="divide-y divide-[var(--border-hairline)]" style={{ overflowAnchor: 'none' }}>
            {stableSorted.map(({ app }, idx) => {
              const share = totalLiveW > 0 ? (app.watts / totalLiveW) * 100 : 0;
              const shareLabel = share > 0 && share < 1 ? '<1%' : `${Math.round(share)}%`;
              const cpuGpuW = app.cpuWatts + app.gpuWatts;
              const vndPerHour = (app.watts / 1000) * Math.max(0, effectiveRateVndPerKwh);
              const hourlyLabel = `${formatVnd(vndPerHour)}/giờ`;
              const cpu = formatWatts(app.cpuWatts);
              const gpu = formatWatts(app.gpuWatts);

              return (
                <li
                  key={app.appKey}
                  title={`${app.name} · CPU ${cpu} · GPU ${gpu}`}
                  className={`${compact ? 'h-[56px]' : 'h-[52px]'} flex items-center gap-3 box-border`}
                >
                  <div className="flex items-center gap-2 shrink-0">
                    <span aria-hidden="true" className="hidden @[430px]:inline font-mono-num text-[11px] text-[var(--text-tertiary)] w-5 text-center">
                      {idx + 1}
                    </span>
                    <AppIcon src={appIcons[app.appKey] ?? app.iconBase64} />
                  </div>
                  <div className="flex-1 min-w-0">
                    <div className="flex items-center gap-2 min-w-0">
                      <span className="truncate text-[13px] font-medium">{app.name}</span>
                      {app.isForeground && (
                        <span className="text-[11px] text-[var(--accent-cost)] shrink-0">Đang dùng</span>
                      )}
                      {compact && (
                        <span className="hidden @[470px]:inline ml-auto font-mono-num text-[11px] shrink-0 text-[var(--text-secondary)]">
                          CPU {cpu} · GPU {gpu}
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 flex items-center gap-2">
                      <div className="h-[5px] flex-1 overflow-hidden rounded-full bg-[var(--bg-subtle)]">
                        <div
                          className="h-full flex rounded-full overflow-hidden bg-[var(--border-strong)]"
                          style={{ width: `${share}%`, transition: 'width 260ms ease-out' }}
                        >
                          {cpuGpuW > 0 && (
                            <>
                              <span
                                style={{ width: `${(app.cpuWatts / cpuGpuW) * 100}%`, transition: 'width 260ms ease-out' }}
                                className="bg-[var(--bar-compute)]"
                              />
                              <span className="flex-1 bg-[var(--bar-peripheral)]" />
                            </>
                          )}
                        </div>
                      </div>
                      <span className="font-mono-num text-[11px] text-[var(--text-secondary)] min-w-[34px] text-right shrink-0">
                        {shareLabel}
                      </span>
                    </div>
                  </div>
                  <div className={`${sensorColumns} font-mono-num text-[11.5px] text-[var(--text-secondary)]`}>
                    <span>{cpu}</span>
                    <span>{gpu}</span>
                    <span>{app.ramMb > 0 ? `${Math.round(app.ramMb)} MB` : '—'}</span>
                  </div>
                  <div className="w-[96px] shrink-0 text-right whitespace-nowrap">
                    <div className="font-mono-num text-[13px] font-semibold">
                      {costMode ? hourlyLabel : formatWatts(app.watts)}
                    </div>
                    <div className="font-mono-num text-[11px] text-[var(--text-secondary)]">
                      {costMode ? formatWatts(app.watts) : hourlyLabel}
                    </div>
                  </div>
                </li>
              );
            })}
          </ol>
        )}
      </div>

      {onViewAll && (
        <button
          type="button"
          onClick={onViewAll}
          className="mt-3 pt-3 border-t border-[var(--border-hairline)] inline-flex items-center justify-center gap-1.5 text-[12.5px] font-medium text-[var(--accent-energy)] hover:underline cursor-pointer"
        >
          Xem chi tiết ứng dụng <UiIcon name="arrow.right" size={14} weight="bold" />
        </button>
      )}
    </SurfaceCard>
  );
}
