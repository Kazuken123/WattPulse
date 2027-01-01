import { memo, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import type { MinutePoint } from '../types/telemetry';
import { formatLocalDateKey } from '../lib/format';
import { Button } from '../ui';
import { computeChartYAxisScale } from './ScreenTimeChart';

const minutesPerHour = 60;
const ticks = [0, 15, 30, 45, 59];
const wattsFormat = new Intl.NumberFormat('vi-VN', { maximumFractionDigits: 1 });
const twoDigits = (value: number) => String(value).padStart(2, '0');
const formatWatts = (watts: number) => `${wattsFormat.format(watts)} W`;

export function hourMinuteSlots(minutes: MinutePoint[], dateKey: string, hour: number): Array<MinutePoint | null> {
  const slots: Array<MinutePoint | null> = Array(minutesPerHour).fill(null);
  for (const point of minutes) {
    if (!Number.isFinite(point.ts) || !Number.isFinite(point.watts) || point.watts < 0) continue;
    const date = new Date(point.ts);
    if (date.getHours() !== hour || formatLocalDateKey(date) !== dateKey) continue;
    const minute = date.getMinutes();
    const existing = slots[minute];
    if (!existing || point.ts >= existing.ts) slots[minute] = point;
  }
  return slots;
}

interface HourActivityDetailProps {
  dateKey: string;
  hour: number;
  currentMinute: number | null;
  minutes: MinutePoint[];
  onClose: () => void;
}

export const HourActivityDetail = memo(function HourActivityDetail({
  dateKey, hour, currentMinute, minutes, onClose,
}: HourActivityDetailProps) {
  const headingId = useId();
  const instructionsId = useId();
  const readoutRef = useRef<HTMLParagraphElement>(null);
  const [requestedMinute, setRequestedMinute] = useState<number | null>(null);
  useLayoutEffect(() => {
    const readout = readoutRef.current;
    const main = readout?.closest('main');
    if (!readout || !main) return;
    const delta = readout.getBoundingClientRect().bottom - main.getBoundingClientRect().bottom + 12;
    if (delta > 0) {
      const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      main.scrollBy({ top: delta, behavior: reducedMotion ? 'instant' : 'smooth' });
    }
  }, []);
  const hourLabel = twoDigits(hour);
  const [year, month, day] = dateKey.split('-').map(Number);
  // Hourly history combines clock repetitions. Avoid putting them on one timeline.
  const start = new Date(year, month - 1, day, hour);
  const end = new Date(year, month - 1, day, hour + 1);
  const clockChange = end.getTime() - start.getTime() !== 3_600_000;
  const slots = useMemo(() => clockChange
    ? Array<MinutePoint | null>(minutesPerHour).fill(null)
    : hourMinuteSlots(minutes, dateKey, hour), [clockChange, minutes, dateKey, hour]);
  const readings = slots.slice(0, currentMinute === null ? minutesPerHour : currentMinute + 1);
  const sampleCount = readings.filter(Boolean).length;
  const { maxVal, yTicks } = computeChartYAxisScale(
    Math.max(0, ...readings.map((point) => point?.watts ?? 0)), 'energy', 'watts',
  );
  const activeMinute = requestedMinute ?? Math.max(0, readings.findIndex(Boolean));
  const isFuture = currentMinute !== null && activeMinute > currentMinute;
  const activePoint = readings[activeMinute];
  const activeValue = clockChange ? 'Giờ thay đổi theo đồng hồ'
    : isFuture ? 'Chưa tới'
      : activePoint ? formatWatts(activePoint.watts) : 'Không có mẫu';
  const readout = `${hourLabel}:${twoDigits(activeMinute)} · ${activeValue}${activeMinute === currentMinute ? ' · Phút chưa kết thúc' : ''}`;

  const selectPointerMinute = (event: PointerEvent<HTMLDivElement>) => {
    const bounds = event.currentTarget.getBoundingClientRect();
    const minute = Math.floor((event.clientX - bounds.left) / bounds.width * minutesPerHour);
    setRequestedMinute(Math.max(0, Math.min(minutesPerHour - 1, minute)));
  };

  return (
    <section className="mt-4 min-w-0 rounded-xl border border-[var(--border-hairline)] bg-[var(--bg-subtle)] p-3 sm:p-4"
      aria-labelledby={headingId} onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault();
          onClose();
        }
      }}>
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h3 id={headingId} className="text-sm font-semibold text-[var(--text-primary)]">
          Công suất trung bình theo phút · {hourLabel}:00–{hourLabel}:59
        </h3>
        <Button variant="ghost" size="sm" onClick={onClose}>Đóng</Button>
      </div>
      <p className="mt-1 text-xs text-[var(--text-secondary)]">
        {sampleCount}/60 phút có mẫu{currentMinute !== null && ` · Giờ chưa kết thúc, đến ${hourLabel}:${twoDigits(currentMinute)}`}
      </p>
      <p className="mt-1 text-xs text-[var(--text-secondary)]">
        Công suất có thể gồm số đo tại ổ cắm và giá trị ước tính.
      </p>
      <div className="mt-3 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2">
        <div className="flex flex-col justify-between text-right text-[11px] font-mono-num text-[var(--text-secondary)]" aria-hidden="true">
          {[...yTicks].reverse().map((tick) => <span key={tick}>{formatWatts(tick)}</span>)}
        </div>
        <div className="relative h-44 touch-pan-y select-none cursor-crosshair rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-[var(--text-primary)]"
          role="slider" tabIndex={0} aria-label="Phút trong giờ" aria-describedby={instructionsId}
          aria-valuemin={0} aria-valuemax={59} aria-valuenow={activeMinute} aria-valuetext={readout}
          onKeyDown={(event) => {
            let next: number;
            switch (event.key) {
              case 'ArrowRight': case 'ArrowUp': next = activeMinute + 1; break;
              case 'ArrowLeft': case 'ArrowDown': next = activeMinute - 1; break;
              case 'Home': next = 0; break;
              case 'End': next = 59; break;
              default: return;
            }
            event.preventDefault();
            setRequestedMinute(Math.min(59, Math.max(0, next)));
          }}
          onPointerDown={(event) => {
            if (event.button !== 0 || !event.isPrimary) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            selectPointerMinute(event);
          }}
          onPointerMove={(event) => {
            if (event.currentTarget.hasPointerCapture(event.pointerId)) selectPointerMinute(event);
          }}>
          <div className="pointer-events-none absolute inset-0 border-y border-[var(--border-strong)]" aria-hidden="true">
            <div className="absolute inset-x-0 top-1/2 border-t border-dashed border-[var(--border-strong)]" />
          </div>
          <div className="pointer-events-none absolute inset-0 grid grid-cols-[repeat(60,minmax(0,1fr))]" aria-hidden="true">
            {slots.map((_, minute) => {
              const point = readings[minute];
              const future = currentMinute !== null && minute > currentMinute;
              return (
                <div key={minute} data-minute={minute} data-state={future ? 'future' : point ? 'sample' : 'gap'}
                  className={`relative flex items-end justify-center ${future ? 'bg-[var(--bg-hover)]' : ''}`}>
                  {point && <span data-watts={point.watts} className="w-3/4 rounded-t-sm bg-[var(--bar-compute)]"
                    style={{ height: point.watts === 0 ? '2px' : `${point.watts / maxVal * 100}%` }} />}
                  {minute === activeMinute && <span className="absolute inset-y-0 left-1/2 border-l border-dashed border-[var(--text-secondary)]" />}
                </div>
              );
            })}
          </div>
        </div>
        <div className="relative col-start-2 mt-1 h-4 text-[10px] font-mono-num text-[var(--text-secondary)]" aria-hidden="true">
          {ticks.map((tick) => <span key={tick}
            className={`absolute ${tick === 0 ? 'left-0' : tick === 59 ? 'right-0' : '-translate-x-1/2'} ${tick === 15 || tick === 45 ? 'hidden sm:inline' : ''}`}
            style={tick > 0 && tick < 59 ? { left: `${(tick + 0.5) / minutesPerHour * 100}%` } : undefined}>
            {hourLabel}:{twoDigits(tick)}
          </span>)}
        </div>
      </div>
      <p ref={readoutRef} className="mt-2 text-sm font-semibold font-mono-num text-[var(--text-primary)]">{readout}</p>
      <p id={instructionsId} className="mt-1 text-xs text-[var(--text-secondary)]">
        {clockChange ? 'Giờ địa phương thay đổi do chỉnh đồng hồ, nên biểu đồ theo phút không khả dụng.'
          : sampleCount === 0 ? 'Không có mẫu theo phút cho giờ này. WattPulse chỉ giữ các mẫu gần đây.'
            : 'Ô trống là phút thiếu mẫu. Vùng mờ là thời gian chưa tới.'}
        {' '}Chạm, kéo hoặc dùng phím mũi tên để xem từng phút.
      </p>
    </section>
  );
});
