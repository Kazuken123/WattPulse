import { describe, expect, it } from 'vitest';
import { computeHardwarePeriodBreakdown } from '../src/lib/hardwareBreakdown';
import { DEFAULT_SETTINGS } from '../src/lib/tariff';
import type { DayRecord, HardwareComponent, HistoryPayload, LiveSnapshot } from '../src/types/telemetry';

function makeComponent(
  overrides: Partial<HardwareComponent> & Pick<HardwareComponent, 'id' | 'name' | 'category' | 'subType' | 'watts'>
): HardwareComponent {
  return {
    connectionType: 'ATX',
    maxWatts: 100,
    source: 'estimated',
    status: 'active',
    details: '',
    enabled: true,
    ...overrides,
  };
}

describe('computeHardwarePeriodBreakdown', () => {
  it('reconciles 2026-12-28 hardware categories, CPU/GPU dynamic-vs-idle split, and system sub-items identically to Overview', () => {
    const settings = {
      ...DEFAULT_SETTINGS,
      tariffMode: 'evn-6-tier' as const,
      vatPercent: 8,
      householdBaselineKwh: 150,
      billingStartDay: 1,
    };

    const today: DayRecord = {
      date: '2026-12-28',
      kwh: 1.402,
      activeSec: 43800,
      totalTrackedSec: 61800,
      sleepSec: 18000,
      sleepKwh: 0.02,
      samples: 27000,
      sumWatts: 3100000,
      peakWatts: 295.4,
      categoryKwh: {
        compute: 0.418,
        display: 0.384,
        peripheral: 0.05,
        system: 0.55,
      },
      hours: [],
      apps: {
        'honkai-star-rail': {
          appKey: 'honkai-star-rail',
          name: 'Honkai: Star Rail',
          exeName: 'StarRail.exe',
          kwh: 0.134,
          foregroundSec: 6800,
          backgroundSec: 0,
          peakWatts: 145,
          sumWatts: 0,
          samples: 0,
          cpuKwh: 0.015,
          gpuKwh: 0.119,
        },
        opera: {
          appKey: 'opera',
          name: 'Opera GX',
          exeName: 'opera.exe',
          kwh: 0.096,
          foregroundSec: 9200,
          backgroundSec: 0,
          peakWatts: 37,
          sumWatts: 0,
          samples: 0,
          cpuKwh: 0.04,
          gpuKwh: 0.056,
        },
      },
      source: 'mixed',
    };

    const history: HistoryPayload = {
      days: [today],
      recentMinutes: [],
      appIcons: {},
    };

    const snapshot: LiveSnapshot = {
      ts: new Date(2026, 11, 28, 20, 30).getTime(),
      wallWatts: 115.8,
      dcInternalWatts: 58.4,
      psuLossWatts: 9.1,
      psuEfficiency: 0.865,
      displayWatts: 48.3,
      peripheralWatts: 5.3,
      categoryWatts: { compute: 20.5, display: 48.3, peripheral: 5.3, system: 41.7 },
      cpuWatts: 4.7,
      cpuSensorReal: true,
      cpuUtilPct: 8,
      cpuTempC: 36,
      gpuWatts: 15.8,
      gpuSensorReal: true,
      gpuUtilPct: 2,
      gpuTempC: 57,
      ramUsedGb: 16,
      ramTotalGb: 32,
      diskPct: 1,
      userActive: true,
      foregroundAppKey: 'wattpulse',
      foregroundTitle: 'WattPulse',
      components: [
        makeComponent({ id: 'cpu-0', name: 'CPU', category: 'compute', subType: 'cpu', watts: 4.7, source: 'sensor' }),
        makeComponent({ id: 'gpu-0', name: 'GPU', category: 'compute', subType: 'gpu', watts: 15.8, source: 'sensor' }),
        makeComponent({ id: 'mon-0', name: '3440x1440 180Hz', category: 'display', subType: 'monitor', watts: 48.3 }),
        makeComponent({ id: 'usb-0', name: 'USB Devices', category: 'peripheral', subType: 'usb', connectionType: 'USB', watts: 5.3, source: 'usb-spec' }),
        makeComponent({ id: 'mb-0', name: 'Motherboard', category: 'system', subType: 'motherboard', watts: 18.4 }),
        makeComponent({ id: 'psu-loss', name: 'Hao hụt nguồn', category: 'system', subType: 'psu', watts: 9.1 }),
        makeComponent({ id: 'ram-0', name: 'RAM 32GB', category: 'system', subType: 'ram', watts: 7.6 }),
        makeComponent({ id: 'cooling-0', name: 'Quạt tản nhiệt', category: 'system', subType: 'cooling', watts: 4.4 }),
        makeComponent({ id: 'storage-0', name: 'SSD NVMe', category: 'system', subType: 'storage', watts: 2.2 }),
      ],
      apps: [],
      todayKwh: 1.402,
      todayCostVnd: 1.402 * 2570.4,
      todayActiveSec: 43800,
      todaySleepSec: 18000,
      todaySleepKwh: 0.02,
      monthKwh: 29.35,
      monthCostVnd: 29.35 * 2570.4,
      monthActiveSec: 670000,
      billingCycleLabel: 'Tháng 12 (từ 01/12)',
      currentRateVndPerKwh: 2570.4,
    };

    const res = computeHardwarePeriodBreakdown({
      history,
      snapshot,
      settings,
      scope: 'today',
      now: new Date(2026, 11, 28, 20, 30),
    });

    // Strict 4-category conservation
    expect(res.rows.reduce((s, r) => s + r.kwh, 0)).toBeCloseTo(res.totalKwh, 6);
    expect(res.rows.reduce((s, r) => s + r.displayCostVnd, 0)).toBe(Math.round(res.totalCostVnd));
    expect(res.rows.reduce((s, r) => s + r.displaySharePct, 0)).toBe(100);

    // CPU & GPU split: dynamic apps (0.230 kWh) + static idle (0.188 kWh) === computeTotal (0.418 kWh)
    expect(res.appsDynamicKwh).toBeCloseTo(0.23, 6);
    expect(res.computeStaticIdleKwh).toBeCloseTo(0.188, 6);
    expect(res.appsDynamicKwh + res.computeStaticIdleKwh).toBeCloseTo(res.computeTotalKwh, 6);
    expect(res.appsDynamicVnd + res.computeStaticIdleVnd).toBe(res.computeTotalVnd);

    // Individual categories match exact values (Màn hình is 0.384 kWh, NOT 0.984 kWh!)
    const disp = res.rows.find((r) => r.category === 'display')!;
    const sys = res.rows.find((r) => r.category === 'system')!;
    expect(disp.kwh).toBeCloseTo(0.384, 6);
    expect(sys.kwh).toBeCloseTo(0.55, 6);

    // System sub-items (MB, PSU, RAM, Cooling, SSD, Sleep) strictly sum to system kWh and VND
    expect(res.systemBreakdown.reduce((s, it) => s + it.estKwh, 0)).toBeCloseTo(sys.kwh, 6);
    expect(res.systemBreakdown.reduce((s, it) => s + it.estCostVnd, 0)).toBe(sys.displayCostVnd);
    expect(res.systemBreakdown.some((it) => it.isExactSleep)).toBe(true);

    // Measured (CPU 4.7 + GPU 15.8 = 20.5W) vs Estimated (95.3W)
    expect(res.measuredLiveWatts).toBeCloseTo(20.5, 2);
    expect(res.estimatedLiveWatts).toBeCloseTo(95.3, 2);
    expect(res.measuredLiveWatts + res.estimatedLiveWatts).toBeCloseTo(115.8, 1);
  });
});
