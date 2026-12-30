import { describe, expect, it } from 'vitest';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { HourActivityDetail, hourMinuteSlots } from '../src/components/HourActivityDetail';
import { formatLocalDateKey } from '../src/lib/format';
import type { MinutePoint } from '../src/types/telemetry';

const dateKey = formatLocalDateKey(new Date(2026, 4, 6));
const point = (hour: number, minute: number, watts: number, day = 6, seconds = 0): MinutePoint => ({
  ts: new Date(2026, 4, day, hour, minute, seconds).getTime(),
  label: '',
  watts,
  kwh: 0,
  categoryWatts: { compute: watts, display: 0, peripheral: 0, system: 0 },
});

const minutes = [
  point(12, 2, 0), point(12, 4, 40),
  point(13, 0, 20), point(13, 15, 40), point(13, 59, 20),
  point(14, 1, 60), point(14, 2, 80), point(14, 3, 60),
];

const render = (hour: number, currentMinute: number | null = null, samples = minutes) =>
  renderToStaticMarkup(createElement(HourActivityDetail, {
    dateKey, hour, currentMinute, minutes: samples, onClose: () => {},
  }));

describe('selected hour power chart with synthetic fixtures', () => {
  it('keeps exact local slots and the newest valid point for a duplicate minute', () => {
    const slots = hourMinuteSlots([
      ...minutes, point(12, 4, 90, 6, 15), point(12, 4, 70, 6, 1),
      point(12, 5, 20, 7), point(12, 6, NaN), point(12, 7, -1),
      { ...point(12, 8, 12), ts: Infinity },
    ], dateKey, 12);

    expect(slots).toHaveLength(60);
    expect(slots.flatMap((reading, minute) => reading ? [[minute, reading.watts]] : [])).toEqual([[2, 0], [4, 90]]);
  });

  it('renders two distinct populated hours on a zero-based W axis', () => {
    const first = render(13);
    const second = render(14);
    expect(first).toContain('13:00–13:59');
    expect(second).toContain('14:00–14:59');
    expect(first).toContain('data-minute="59" data-state="sample"');
    expect(second).toContain('data-minute="59" data-state="gap"');
    expect(first).toMatch(/data-watts="40"[^>]+height:66\.66666666666666%/);
    expect(second).toMatch(/data-watts="80"[^>]+height:80%/);
    expect(first).toContain('>0 W<');
    expect(first).toContain('>60 W<');
    expect(second).toContain('>100 W<');
    expect(second).toContain('aria-valuetext="14:01 · 60 W"');
  });

  it('separates recorded zero, a missing slot, current partial minute and future', () => {
    const html = render(12, 4, [...minutes, point(12, 5, 900)]);
    expect(html).toContain('2/60 phút có mẫu');
    expect(html).toContain('đến 12:04');
    expect(html).toContain('data-minute="2" data-state="sample"');
    expect(html).toMatch(/data-watts="0"[^>]+height:2px/);
    expect(html).toContain('aria-valuetext="12:02 · 0 W"');
    expect(html).toContain('data-minute="3" data-state="gap"');
    expect(html).toContain('data-minute="4" data-state="sample"');
    expect(html).toContain('data-minute="5" data-state="future"');
    expect(html).not.toContain('data-watts="900"');
    expect(render(12, 4, [point(12, 4, 40)])).toContain('12:04 · 40 W · Phút chưa kết thúc');
  });

  it('keeps the full grid when retained minutes do not cover the selected hour', () => {
    const html = render(11);
    expect(html).toContain('11:00–11:59');
    expect(html).toContain('Không có mẫu theo phút cho giờ này');
    expect(html.match(/data-state="gap"/g)).toHaveLength(60);
    expect(html).not.toContain('data-watts=');
  });
});
