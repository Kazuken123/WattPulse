import { describe, expect, it } from 'vitest';
import {
  aggregateAppUsage,
  formatLivePowerBadge,
  getUsageListColumnLabels,
} from '../src/components/AppUsageList';
import { formatKwh, formatWatts } from '../src/lib/format';
import type { HourAppAccumulated } from '../src/types/telemetry';

const hour: HourAppAccumulated = {
  appKey: 'sample', name: 'Sample', exeName: 'sample.exe',
  kwh: 0.02, cpuKwh: 0.015, gpuKwh: 0.005, foregroundSec: 600,
  backgroundSec: 1200, peakWatts: 65, source: 'live',
};

describe('Dashboard usage summaries', () => {
  it('weights averages by sample count and retains the peak over the whole period', () => {
    const first = { ...hour, sumWatts: 120, samples: 3 };
    const next = { ...hour, sumWatts: 80, samples: 1, peakWatts: 80 };
    const rows = aggregateAppUsage([{ sample: first }, { sample: next }], [], {}, 2500);
    expect(rows[0]).toMatchObject({ avgWatts: 50, kwh: 0.04, costVnd: 100, peakWatts: 80 });
    expect(first.kwh).toBe(0.02);
  });

  it('uses the tracked duration when hourly samples are unavailable', () => {
    const rows = aggregateAppUsage([{ sample: hour }], [], {}, 2500);
    expect(rows[0].avgWatts).toBeCloseTo(40);
    expect(aggregateAppUsage([], [], {}, 2500)).toEqual([]);
  });

  it('uses the same decimal separator for watts and small energy readings', () => {
    expect(formatWatts(12.5)).toBe('12,5 W');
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
});
