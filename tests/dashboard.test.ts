import { describe, expect, it } from 'vitest';
import {
  aggregateAppUsage,
  formatLivePowerBadge,
  getUsageListColumnLabels,
} from '../src/components/AppUsageList';
import { allocateLargestRemainder, formatKwh, formatWatts } from '../src/lib/format';
import type { HourAppAccumulated } from '../src/types/telemetry';

const hour: HourAppAccumulated = {
  appKey: 'sample', name: 'Sample', exeName: 'sample.exe',
  kwh: 0.02, cpuKwh: 0.015, gpuKwh: 0.005, foregroundSec: 600,
  backgroundSec: 1200, peakWatts: 65, source: 'live',
};

describe('Dashboard usage summaries', () => {
  it('computes time-weighted average watts across periods and retains the peak over the whole period', () => {
    const first = { ...hour, kwh: 0.03, foregroundSec: 900, backgroundSec: 1800, sumWatts: 120, samples: 3 };
    const next = { ...hour, kwh: 0.02, foregroundSec: 300, backgroundSec: 600, sumWatts: 80, samples: 1, peakWatts: 80 };
    const rows = aggregateAppUsage([{ sample: first }, { sample: next }], [], {}, 2500);
    expect(rows[0]).toMatchObject({ avgWatts: 50, kwh: 0.05, costVnd: 125, peakWatts: 80 });
    expect(first.kwh).toBe(0.03);
  });

  it('uses the tracked duration when hourly samples are unavailable', () => {
    const rows = aggregateAppUsage([{ sample: hour }], [], {}, 2500);
    expect(rows[0].avgWatts).toBeCloseTo(40);
    expect(aggregateAppUsage([], [], {}, 2500)).toEqual([]);
  });

  it('uses the same decimal separator for watts and small energy readings and converts >=1000 W to kW', () => {
    expect(formatWatts(12.5)).toBe('12,5 W');
    expect(formatWatts(999.9, 1)).toBe('999,9 W');
    expect(formatWatts(999.9, 0)).toBe('1 kW');
    expect(formatWatts(1000)).toBe('1 kW');
    expect(formatWatts(1250)).toBe('1,25 kW');
    expect(formatWatts(1500)).toBe('1,5 kW');
    expect(formatWatts(12500)).toBe('12,5 kW');
    expect(formatWatts(125400)).toBe('125,4 kW');
    expect(formatKwh(0.0125, true)).toBe('12,5 Wh');
  });

  it('explicitly labels cumulative history columns and instantaneous live power badges', () => {
    expect(getUsageListColumnLabels('power', 'energy')).toEqual({
      barLabel: 'Tỷ trọng tổng điện năng tích lũy',
      valueLabel: 'Tổng điện năng',
    });
    expect(getUsageListColumnLabels('power', 'cost')).toEqual({
      barLabel: 'Tỷ trọng tổng tiền điện tích lũy',
      valueLabel: 'Tổng tiền điện',
    });
    expect(getUsageListColumnLabels('time', 'energy')).toEqual({
      barLabel: 'Tỷ trọng thời gian sử dụng',
      valueLabel: 'Thời gian',
    });
    expect(formatLivePowerBadge(0.3)).toBeNull();
    expect(formatLivePowerBadge(1.4)).toBe('Hiện tại 1,4 W');
  });

  it('allocates rounded integer VND parts via largest remainder so categories sum identically to total', () => {
    // Reproduces 2026-12-28 category costs that previously rounded to 345+125+58+42+9.9 = 579.9 != 581
    const raw = [345.33, 125.18, 58.42, 42.35, 9.9];
    const allocated = allocateLargestRemainder(raw, 581);
    expect(allocated).toEqual([345, 125, 59, 42, 10]);
    expect(allocated.reduce((a, b) => a + b, 0)).toBe(581);
  });
});
