import { useId, useState } from 'react';
import type { LiveSnapshot, ThermalSample } from '../types/telemetry';
import {
  nearestSample, selectedSampleIndex, thermalBounds, thermalSegments, WINDOW_MS, type Channel,
} from '../lib/thermalChart';
import { SurfaceCard } from '../ui';

const series = [
  { key: 'cpuC', name: 'CPU', color: 'var(--accent-energy)' },
  { key: 'gpuC', name: 'GPU', color: 'var(--accent-warn)' },
] as const;
const sources = {
  'intel-msr': 'MSR', 'amd-smn': 'SMN', 'shm-intel-msr': 'MSR · SHM',
  'shm-amd-smn': 'SMN · SHM', nvml: 'NVML', hwmon: 'hwmon',
  none: '', 'acpi-zone': '',
};

function temperature(c: number | null | undefined) {
  return c != null && Number.isFinite(c) && c > 0 ? `${String(c).replace('.', ',')} °C` : '—';
}

function timeLabel(ts: number) {
  const date = new Date(ts);
  const time = date.toLocaleTimeString('vi-VN', { hour12: false });
  const ms = date.getMilliseconds();
  return ms ? `${time},${String(ms).padStart(3, '0')}` : time;
}

function readingLabel(s: ThermalSample) {
  return `${timeLabel(s.ts)} · CPU ${temperature(s.cpuC)} · GPU ${temperature(s.gpuC)}`;
}

function Trace({ samples, channel, color, limits }: {
  samples: ThermalSample[];
  channel: Channel;
  color: string;
  limits: [number, number];
}) {
  const runs = thermalSegments(samples, channel, limits);
  const gpu = channel === 'gpuC';
  const path = runs.filter(run => run.length > 1).map(run =>
    'M' + run.map(p => `${p.x * 600} ${p.y * 160}`).join('L')
  ).join('');
  return (
    <div className="absolute inset-0 pointer-events-none" aria-hidden="true" style={{ color }}>
      <svg className="absolute inset-0 h-full w-full overflow-visible" viewBox="0 0 600 160" preserveAspectRatio="none">
        {path && <path d={path} fill="none" stroke="currentColor" strokeWidth={2} strokeLinejoin="round"
          strokeDasharray={gpu ? '6 4' : undefined} vectorEffect="non-scaling-stroke" />}
      </svg>
      {runs.map((run, i) => {
        const p = run[run.length - 1];
        if (run.length > 1 && p.x !== 1) return null;
        return <span key={i} className={`absolute size-2 -translate-1/2 border border-[var(--ui-surface)] bg-current ${gpu ? 'rotate-45' : 'rounded-full'}`}
          style={{ left: `${p.x * 100}%`, top: `${p.y * 100}%` }} />;
      })}
    </div>
  );
}

export function TemperatureChart({ snapshot }: { snapshot: LiveSnapshot | null }) {
  const history = snapshot?.thermalHistory;
  const samples = history?.samples ?? [];
  const current = samples.at(-1);
  const [selectedTs, select] = useState<number | null>(null);
  const hintId = useId();
  const index = selectedSampleIndex(samples, selectedTs);
  const selected = samples[index];
  const x = current && selected ? 1 - (current.ts - selected.ts) / WINDOW_MS : 1;
  const limits = thermalBounds(samples);
  const [low, high] = limits;
  const hasData = samples.some(s => s.cpuC != null || s.gpuC != null);
  const acpi = snapshot?.cpuTempSource === 'acpi-zone';
  const aging = snapshot?.cpuTempSource?.startsWith('shm-') && (snapshot.cpuTempAgeMs ?? 0) >= 4000;

  return (
    <SurfaceCard padding="none" className="px-5 py-4">
      <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-3">
        <div>
          <h2 className="text-[15px] font-semibold">Nhiệt độ CPU và GPU</h2>
          <p className="mt-1 text-[12px] text-[var(--ui-text-muted)]">60 giây gần nhất</p>
        </div>
        <div className="flex flex-wrap gap-x-6 gap-y-2">
          {series.map(({ key, name, color }) => {
            const c = current?.[key];
            const source = key === 'cpuC' ? history?.cpuSource : history?.gpuSource;
            const status = key === 'cpuC' && acpi ? 'Chỉ có vùng ACPI'
              : key === 'cpuC' && aging ? 'Mẫu đã cũ'
              : c == null ? 'Chưa có số đo' : sources[source ?? 'none'];
            return (
              <div key={key}>
                <div className="flex items-center gap-2 text-[12px] font-semibold">
                  <span aria-hidden="true" className="w-5 border-t-2" style={{ borderColor: color,
                    borderTopStyle: key === 'gpuC' ? 'dashed' : 'solid' }} />
                  {name}
                  <span className="font-mono-num text-[16px]" style={{ color }}>{temperature(c)}</span>
                </div>
                <div className="mt-0.5 text-right text-[11px] text-[var(--ui-text-muted)]">{status}</div>
              </div>
            );
          })}
        </div>
      </div>
      {!hasData ? (
        <p className="mt-4 rounded-[var(--ui-radius-md)] bg-[var(--ui-surface-subtle)] p-4 text-center text-[12px] text-[var(--ui-text-muted)]">
          Chưa có dữ liệu nhiệt độ từ cảm biến CPU hoặc GPU.
        </p>
      ) : (
        <figure className="mt-6">
          <div className="relative ml-12 mr-2 h-40">
            {Array.from({ length: (high - low) / 20 + 1 }, (_, i) => (
              <div key={i} aria-hidden="true" className="absolute inset-x-0 border-t border-[var(--ui-border)]"
                style={{ top: `${i * 2000 / (high - low)}%` }}>
                <span className="font-mono-num absolute right-full mr-3 -translate-y-1/2 whitespace-nowrap text-[11px] text-[var(--ui-text-muted)]">
                  {high - i * 20} °C
                </span>
              </div>
            ))}
            {series.map(({ key, color }) => <Trace key={key} samples={samples} channel={key} color={color} limits={limits} />)}
            <div role="slider" tabIndex={0} aria-label="Xem từng mẫu nhiệt độ" aria-describedby={hintId}
              aria-valuemin={0} aria-valuemax={samples.length - 1} aria-valuenow={index}
              aria-valuetext={readingLabel(selected)}
              className="absolute inset-0 cursor-crosshair rounded-sm"
              onPointerMove={event => {
                const box = event.currentTarget.getBoundingClientRect();
                select(nearestSample(samples, (event.clientX - box.left) / box.width).ts);
              }}
              onPointerLeave={() => select(null)}
              onFocus={() => select(selected.ts)} onBlur={() => select(null)}
              onKeyDown={event => {
                if (event.key === 'Escape') { select(null); return; }
                const last = samples.length - 1;
                const keys: Record<string, number> = {
                  ArrowLeft: index - 1, ArrowDown: index - 1, ArrowRight: index + 1, ArrowUp: index + 1,
                  Home: 0, End: last,
                };
                if (!(event.key in keys)) return;
                event.preventDefault();
                select(samples[Math.min(last, Math.max(0, keys[event.key]))].ts);
              }}>
              {selectedTs != null && (
                <div className="pointer-events-none absolute inset-y-0 border-l border-[var(--ui-text-muted)]" style={{ left: `${x * 100}%` }}>
                  <div aria-hidden="true" style={x > 0.5 ? { right: 8 } : { left: 8 }}
                    className="absolute top-2 whitespace-nowrap rounded-[var(--ui-radius-sm)] border border-[var(--ui-border)] bg-[var(--ui-surface-elevated)] px-3 py-2 text-[12px] shadow-[var(--ui-shadow-popover)]">
                    <div className="font-mono-num mb-1 text-[var(--ui-text-muted)]">{timeLabel(selected.ts)}</div>
                    {series.map(s => <div key={s.key} className="flex justify-between gap-3">{s.name}
                      <strong className="font-mono-num" style={{ color: s.color }}>{temperature(selected[s.key])}</strong>
                    </div>)}
                  </div>
                </div>
              )}
            </div>
          </div>
          <div className="ml-12 mr-2 mt-2 flex justify-between text-[11px] text-[var(--ui-text-muted)]" aria-hidden="true">
            {['−60 s', '−45 s', '−30 s', '−15 s', 'Bây giờ'].map(t => <span key={t}>{t}</span>)}
          </div>
          <figcaption id={hintId} className="mt-3 text-[11px] text-[var(--ui-text-muted)]">
            Di chuột hoặc dùng phím mũi tên để xem từng mẫu. Đường đứt quãng khi thiếu dữ liệu.
          </figcaption>
        </figure>
      )}
    </SurfaceCard>
  );
}
