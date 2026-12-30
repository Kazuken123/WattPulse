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
  tempMuted?: boolean;
  tempSourceNote?: string;
  wattsText: string;
}

const STALE_SHM_TEMP_AGE_MS = 4000;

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

function buildCpuTempPresentation(
  snapshot: LiveSnapshot,
  cpuTemp: { text: string; available: boolean }
): Pick<ComputeMetricBlock, 'tempTitle' | 'tempMuted' | 'tempSourceNote'> {
  if (!cpuTemp.available) {
    return {
      tempTitle: 'Chưa đọc được nhiệt độ CPU (cần dịch vụ PawnIO)',
      tempMuted: false,
    };
  }

  if (snapshot.cpuTempSource === 'acpi-zone') {
    return {
      tempTitle: `Nhiệt độ vùng ACPI (dự phòng, không phải gói CPU): ${cpuTemp.text}`,
      tempMuted: true,
      tempSourceNote: 'ACPI',
    };
  }

  const isShmPackage =
    snapshot.cpuTempSource === 'shm-intel-msr' || snapshot.cpuTempSource === 'shm-amd-smn';
  if (
    isShmPackage &&
    typeof snapshot.cpuTempAgeMs === 'number' &&
    Number.isFinite(snapshot.cpuTempAgeMs) &&
    snapshot.cpuTempAgeMs >= STALE_SHM_TEMP_AGE_MS
  ) {
    const ageSec = Math.round(snapshot.cpuTempAgeMs / 1000);
    return {
      tempTitle: `Nhiệt độ gói CPU (mẫu cách đây ${ageSec} giây): ${cpuTemp.text}`,
      tempMuted: true,
      tempSourceNote: `${ageSec}s`,
    };
  }

  return {
    tempTitle: `Nhiệt độ gói CPU: ${cpuTemp.text}`,
    tempMuted: false,
  };
}

export function buildComputeMetricBlocks(snapshot: LiveSnapshot): ComputeMetricBlock[] {
  const cpuTemp = formatTempC(snapshot.cpuTempC);
  const gpuTemp = formatTempC(snapshot.gpuTempC);
  const cpuTempMeta = buildCpuTempPresentation(snapshot, cpuTemp);
  const gpuLoadText =
    snapshot.gpuUtilSource === 'unavailable' ? '—' : formatLoadPct(snapshot.gpuUtilPct);
  const gpuTempTitle = !gpuTemp.available
    ? 'GPU chưa cung cấp cảm biến nhiệt độ'
    : snapshot.gpuTempSource === 'nvml'
      ? `Nhiệt độ GPU (NVML): ${gpuTemp.text}`
      : snapshot.gpuTempSource === 'hwmon'
        ? `Nhiệt độ GPU (hwmon): ${gpuTemp.text}`
        : `Nhiệt độ GPU: ${gpuTemp.text}`;

  return [
    {
      id: 'cpu',
      label: 'CPU',
      loadText: formatLoadPct(snapshot.cpuUtilPct),
      tempText: cpuTemp.text,
      hasTemp: cpuTemp.available,
      ...cpuTempMeta,
      wattsText: formatWatts(snapshot.cpuWatts),
    },
    {
      id: 'gpu',
      label: 'GPU',
      loadText: gpuLoadText,
      tempText: gpuTemp.text,
      hasTemp: gpuTemp.available,
      tempTitle: gpuTempTitle,
      tempMuted: false,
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
          <div className="sidebar-sensor-watts px-1.5 min-[1120px]:px-2 mt-0.5 mb-2 text-[22px] leading-7 font-semibold tracking-tight whitespace-nowrap">
            <AnimatedNumber value={snapshot.wallWatts} formatter={(v) => formatWatts(v)} />
          </div>

          <div className="sidebar-sensor-compute space-y-1.5">
            {computeBlocks.map((block) => (
              <div
                key={block.id}
                className="sidebar-compute-card rounded-[10px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)] px-1.5 py-1.5 min-[1120px]:px-2"
              >
                <div className="mb-1 flex items-center gap-1.5">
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
                    <dd className="mt-0.5 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight text-[var(--text-primary)] whitespace-nowrap">
                      {block.loadText}
                    </dd>
                  </div>
                  <div
                    className="min-w-0 px-1 min-[1120px]:px-1.5 text-center"
                    title={block.tempTitle}
                  >
                    <dt className="truncate text-[10px] leading-none text-[var(--text-tertiary)]">
                      Nhiệt
                      {block.tempSourceNote && (
                        <span className="ml-0.5 text-[8.5px] font-medium opacity-80">
                          ·{block.tempSourceNote}
                        </span>
                      )}
                    </dt>
                    <dd
                      title={block.tempTitle}
                      className={`mt-0.5 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight whitespace-nowrap ${
                        !block.hasTemp
                          ? 'text-[var(--text-tertiary)]'
                          : block.tempMuted
                            ? 'text-[var(--text-secondary)]'
                            : 'text-[var(--text-primary)]'
                      }`}
                    >
                      {block.tempText}
                    </dd>
                  </div>
                  <div className="min-w-0 pl-1 min-[1120px]:pl-1.5 text-right">
                    <dt className="text-[10px] leading-none text-[var(--text-tertiary)]">Điện</dt>
                    <dd className="mt-0.5 font-semibold text-[10.5px] min-[1120px]:text-[11.5px] leading-tight text-[var(--text-primary)] whitespace-nowrap">
                      {block.wattsText}
                    </dd>
                  </div>
                </dl>
              </div>
            ))}
          </div>

          <dl className="sidebar-sensor-secondary mt-2 space-y-1 px-1.5 min-[1120px]:px-2">
            {secondaryRows.map(([name, watts, hint]) => (
              <div key={name} className="flex items-center justify-between" title={hint}>
                <dt className="text-[var(--text-secondary)]">{name}</dt>
                <dd className="font-medium text-[var(--text-primary)] whitespace-nowrap">{formatWatts(watts)}</dd>
              </div>
            ))}
          </dl>

          <div className="sidebar-sensor-tariff mx-1.5 min-[1120px]:mx-2 mt-2.5 border-t border-[var(--border-hairline)] pt-2 text-[var(--text-secondary)]">
            Đơn giá hiện tại
            <div className="mt-0.5 font-semibold text-[var(--accent-cost)] whitespace-nowrap">
              {formatVnd(snapshot.currentRateVndPerKwh)}/kWh
            </div>
          </div>
        </>
      )}
    </section>
  );
}
