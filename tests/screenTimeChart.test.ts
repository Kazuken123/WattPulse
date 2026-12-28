import { describe, expect, it } from 'vitest';
import {
  computeChartYAxisScale,
  findDefaultInteractiveBarIndex,
  findNextInteractiveBarIndex,
  hasChartBarData,
  type ChartBarDatum,
} from '../src/components/ScreenTimeChart';

function makeBar(overrides: Partial<ChartBarDatum> = {}): ChartBarDatum {
  return {
    key: 'h-0',
    label: '00h',
    fullTitle: '00:00 – 00:59',
    kwh: 0,
    costVnd: 0,
    avgWatts: 0,
    peakWatts: 0,
    activeSec: 0,
    categoryKwh: { compute: 0, display: 0, peripheral: 0, system: 0 },
    categoryCostVnd: { compute: 0, display: 0, peripheral: 0, system: 0 },
    ...overrides,
  };
}

describe('ScreenTimeChart empty-bar detail gating', () => {
  it('treats empty or future slots with zero data as non-interactive across modes', () => {
    const emptyHour = makeBar({ key: 'h-21', label: '21h', fullTitle: '21:00 – 21:59' });
    const paddedSlot = makeBar({ key: 'pad-1', label: '', fullTitle: 'Chưa có dữ liệu', kwh: 0.1, costVnd: 250, avgWatts: 100 });
    const activeHour = makeBar({ key: 'h-15', label: '15h', kwh: 0.18, costVnd: 450, avgWatts: 180 });
    const liveMinute = makeBar({ key: 'm-1', label: '16:15', kwh: 0, costVnd: 0, avgWatts: 145 });

    expect(hasChartBarData(emptyHour, 'energy', 'kwh')).toBe(false);
    expect(hasChartBarData(emptyHour, 'cost', 'kwh')).toBe(false);
    expect(hasChartBarData(emptyHour, 'energy', 'watts')).toBe(false);

    expect(hasChartBarData(paddedSlot, 'energy', 'kwh')).toBe(false);
    expect(hasChartBarData(paddedSlot, 'energy', 'watts')).toBe(false);

    expect(hasChartBarData(activeHour, 'energy', 'kwh')).toBe(true);
    expect(hasChartBarData(activeHour, 'cost', 'kwh')).toBe(true);

    expect(hasChartBarData(liveMinute, 'energy', 'watts')).toBe(true);
    expect(hasChartBarData(liveMinute, 'energy', 'kwh')).toBe(false);
  });

  it('picks only non-empty bars for default focus and keyboard navigation', () => {
    const bars = [
      makeBar({ key: 'h-12', label: '12h', kwh: 0.15, costVnd: 375 }),
      makeBar({ key: 'h-13', label: '13h', kwh: 0, costVnd: 0 }),
      makeBar({ key: 'h-14', label: '14h', kwh: 0.05, costVnd: 125 }),
      makeBar({ key: 'h-15', label: '15h', kwh: 0, costVnd: 0, isCurrent: true }),
      makeBar({ key: 'h-16', label: '16h', kwh: 0, costVnd: 0 }),
    ];

    // Current bar has no data yet, so default focus falls back to the first bar with data
    expect(findDefaultInteractiveBarIndex(bars, 'energy', 'kwh')).toBe(0);

    // Selected bar with data takes precedence
    expect(findDefaultInteractiveBarIndex(bars, 'energy', 'kwh', 'h-14')).toBe(2);

    // Selected bar without data is ignored
    expect(findDefaultInteractiveBarIndex(bars, 'energy', 'kwh', 'h-16')).toBe(0);

    // Keyboard navigation skips empty bars
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 0, 'next')).toBe(2);
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 2, 'next')).toBe(2);
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 2, 'prev')).toBe(0);
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 0, 'prev')).toBe(0);
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 2, 'first')).toBe(0);
    expect(findNextInteractiveBarIndex(bars, 'energy', 'kwh', 0, 'last')).toBe(2);
  });

  it('returns -1 when every bar in the chart is empty', () => {
    const emptyBars = [
      makeBar({ key: 'h-0', label: '00h' }),
      makeBar({ key: 'h-1', label: '01h' }),
    ];

    expect(findDefaultInteractiveBarIndex(emptyBars, 'energy', 'kwh')).toBe(-1);
    expect(findNextInteractiveBarIndex(emptyBars, 'energy', 'kwh', 0, 'next')).toBe(-1);
    expect(findNextInteractiveBarIndex(emptyBars, 'energy', 'kwh', 0, 'first')).toBe(-1);
  });

  it('chooses even-halvable Y-axis ticks so the midpoint is always exactly half of the ceiling', () => {
    // Previously rawMax=0.192 gave ceil=0.25 and midpoint=0.125 which formatted as 0,13 != 0,25/2
    const kwhScale = computeChartYAxisScale(0.192, 'energy', 'kwh');
    expect(kwhScale.yTicks[2]).toBe(0.24);
    expect(kwhScale.yTicks[1]).toBe(0.12);

    for (const raw of [0.003, 0.015, 0.08, 0.192, 0.42, 1.35, 3.7]) {
      const s = computeChartYAxisScale(raw, 'energy', 'kwh');
      expect(s.yTicks[1] * 2).toBeCloseTo(s.yTicks[2], 6);
    }
    for (const raw of [15, 140, 480, 1800, 9500]) {
      const s = computeChartYAxisScale(raw, 'cost', 'kwh');
      expect(s.yTicks[1] * 2).toBeCloseTo(s.yTicks[2], 6);
    }
    for (const raw of [60, 180, 420, 1250]) {
      const s = computeChartYAxisScale(raw, 'energy', 'watts');
      expect(s.yTicks[1] * 2).toBeCloseTo(s.yTicks[2], 6);
    }
  });
});
