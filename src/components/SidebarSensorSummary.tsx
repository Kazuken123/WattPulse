import type { LiveSnapshot } from '../types/telemetry';
import { formatVnd, formatWatts } from '../lib/format';
import { AnimatedNumber } from './AnimatedNumber';

export interface ComputeMetricBlock {
  id: 'cpu' | 'gpu';
  label: 'CPU' | 'GPU';
  loadText: string;
  tempText: string;
  hasTemp: boolean;
  tempTitle: string;
  wattsText: string;
}

function formatLoadPct(value: number): string {
  if (!Number.isFinite(value)) return '0%';
  const clamped = Math.max(0, Math.min(100, Math.round(value)));
  return `${clamped}%`;
}

function formatTempC(value: number | undefined): { text: string; available: boolean } {
  if (typeof value !== 'number' || !Number.isFinite(value) || value <= 0) {
    return { text: '—', available: false };
  }
  return { text: `${Math.round(value)}°C`, available: true };
}

export function buildComputeMetricBlocks(snapshot: LiveSnapshot): ComputeMetricBlock[] {
  const cpuTemp = formatTempC(snapshot.cpuTempC);
  const gpuTemp = formatTempC(snapshot.gpuTempC);

  return [
    {
      id: 'cpu',
      label: 'CPU',
      loadText: formatLoadPct(snapshot.cpuUtilPct),
      tempText: cpuTemp.text,
      hasTemp: cpuTemp.available,
      tempTitle: cpuTemp.available
        ? `Nhiệt độ gói CPU: ${cpuTemp.text}`
        : 'Chưa đọc được nhiệt độ CPU (cần dịch vụ PawnIO)',
      wattsText: formatWatts(snapshot.cpuWatts),
    },
    {
      id: 'gpu',
      label: 'GPU',
      loadText: formatLoadPct(snapshot.gpuUtilPct),
      tempText: gpuTemp.text,
      hasTemp: gpuTemp.available,
      tempTitle: gpuTemp.available
        ? `Nhiệt độ GPU: ${gpuTemp.text}`
        : 'GPU chưa cung cấp cảm biến nhiệt độ',
      wattsText: formatWatts(snapshot.gpuWatts),
    },
  ];
}

interface SidebarSensorSummaryProps {
  snapshot: LiveSnapshot | null;
}

export function SidebarSensorSummary({ snapshot }: SidebarSensorSummaryProps) {
  const computeBlocks = snapshot ? buildComputeMetricBlocks(snapshot) : null;
  const secondaryRows = snapshot
    ? ([
        ['Màn hình', snapshot.displayWatts, 'Màn hình hiển thị'],
        ['Ngoại vi', snapshot.peripheralWatts, 'Chuột, bàn phím, tai nghe và thiết bị USB'],
        ['Hệ thống', snapshot.categoryWatts.system, 'RAM, bo mạch, SSD, quạt và hao hụt nguồn PSU'],
      ] as const)
    : null;

  return (
    <section className="sensor-readings text-xs">
      <div className="px-1.5 min-[1120px]:px-2 flex items-center gap-2 font-medium text-[var(--text-secondary)]">
        <span
          className={`size-2 shrink-0 rounded-full ${
            snapshot ? 'bg-[var(--accent-cost)] animate-live-dot' : 'bg-[var(--text-tertiary)]'
          }`}
        />
        <span className="truncate">
          {!snapshot
            ? 'Chờ dữ liệu'
            : snapshot.smartPlug?.connected && (snapshot.smartPlug.wallWatts ?? 0) > 5
              ? 'Đo tại ổ cắm'
              : 'Công suất ước tính'}
        </span>
      </div>

      {snapshot && computeBlocks && secondaryRows && (
        <>
          <div className="px-1.5 min-[1120px]:px-2 mt-1 mb-3 text-2xl font-semibold tracking-tight">
            <AnimatedNumber value={snapshot.wallWatts} formatter={(v) => formatWatts(v)} />
          </div>

          <div className="space-y-2">
            {computeBlocks.map((block) => (
              <div
                key={block.id}
                className="rounded-[10px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)] px-1.5 py-2 min-[1120px]:px-2"
              >
                <div className="mb-1.5 flex items-center gap-1.5">
                  <span
                    className="size-1.5 rounded-full"
                    style={{
                      background:
                        block.id === 'cpu' ? 'var(--accent-energy)' : 'var(--accent-cost)',
                    }}
                  />
                  <span className="text-[11px] font-semibold tracking-wide text-[var(--text-secondary)]">
                    {block.label}
                  </span>
                </div>

                <dl className="grid grid-cols-3 divide-x divide-[var(--border-hairline)]">
                  <div className="min-w-0 pr-1 min-[1120px]:pr-1.5">
                    <dt className="text-[10px] leading-none text-[var(--text-tertiary)]">Tải</dt>
                    <dd className="mt-1 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight text-[var(--text-primary)] whitespace-nowrap">
                      {block.loadText}
                    </dd>
                  </div>
                  <div className="min-w-0 px-1 min-[1120px]:px-1.5 text-center">
                    <dt className="text-[10px] leading-none text-[var(--text-tertiary)]">Nhiệt</dt>
                    <dd
                      title={block.tempTitle}
                      className={`mt-1 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight whitespace-nowrap ${
                        block.hasTemp ? 'text-[var(--text-primary)]' : 'text-[var(--text-tertiary)]'
                      }`}
                    >
                      {block.tempText}
                    </dd>
                  </div>
                  <div className="min-w-0 pl-1 min-[1120px]:pl-1.5 text-right">
                    <dt className="text-[10px] leading-none text-[var(--text-tertiary)]">Điện</dt>
                    <dd className="mt-1 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight text-[var(--text-primary)] whitespace-nowrap">
                      {block.wattsText}
                    </dd>
                  </div>
                </dl>
              </div>
            ))}
          </div>

          <dl className="mt-2.5 space-y-1.5 px-1.5 min-[1120px]:px-2">
            {secondaryRows.map(([name, watts, hint]) => (
              <div key={name} className="flex items-center justify-between" title={hint}>
                <dt className="text-[var(--text-secondary)]">{name}</dt>
                <dd className="font-medium text-[var(--text-primary)]">{formatWatts(watts)}</dd>
              </div>
            ))}
          </dl>

          <div className="mx-1.5 min-[1120px]:mx-2 mt-3 border-t border-[var(--border-hairline)] pt-2.5 text-[var(--text-secondary)]">
            Đơn giá hiện tại
            <div className="mt-1 font-semibold text-[var(--accent-cost)]">
              {formatVnd(snapshot.currentRateVndPerKwh)}/kWh
            </div>
          </div>
        </>
      )}
    </section>
  );
}
