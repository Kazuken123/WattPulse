import { describe, expect, it } from 'vitest';
import { buildComputeMetricBlocks } from '../src/components/SidebarSensorSummary';
import type { LiveSnapshot } from '../src/types/telemetry';

function makeSnapshot(overrides: Partial<LiveSnapshot> = {}): LiveSnapshot {
  return {
    ts: 1_700_000_000_000,
    wallWatts: 155.6,
    dcInternalWatts: 102.0,
    psuLossWatts: 11.3,
    psuEfficiency: 0.9,
    displayWatts: 36.0,
    peripheralWatts: 6.3,
    categoryWatts: { compute: 55.1, display: 36.0, peripheral: 6.3, system: 58.2 },
    cpuWatts: 16.7,
    cpuSensorReal: true,
    cpuUtilPct: 27.4,
    cpuTempC: 46.2,
    gpuWatts: 38.4,
    gpuSensorReal: true,
    gpuUtilPct: 18.6,
    gpuTempC: 49.0,
    ramUsedGb: 12.4,
    ramTotalGb: 32.0,
    diskPct: 3.0,
    userActive: true,
    foregroundAppKey: 'chrome',
    foregroundTitle: 'Browser',
    components: [],
    apps: [],
    todayKwh: 0.5,
    todayCostVnd: 1500,
    todayActiveSec: 3600,
    monthKwh: 20,
    monthCostVnd: 60000,
    monthActiveSec: 72000,
    billingCycleLabel: 'Tháng 12',
    currentRateVndPerKwh: 3000,
    ...overrides,
  };
}

describe('SidebarSensorSummary compute metric blocks', () => {
  it('builds symmetric CPU and GPU blocks with load, temperature, and watts', () => {
    const blocks = buildComputeMetricBlocks(makeSnapshot());
    expect(blocks).toHaveLength(2);
    expect(blocks[0]).toMatchObject({
      id: 'cpu',
      label: 'CPU',
      loadText: '27%',
      tempText: '46°C',
      hasTemp: true,
      wattsText: '16,7 W',
    });
    expect(blocks[1]).toMatchObject({
      id: 'gpu',
      label: 'GPU',
      loadText: '19%',
      tempText: '49°C',
      hasTemp: true,
      wattsText: '38,4 W',
    });
  });

  it('uses an em-dash fallback when CPU or GPU temperature is unavailable', () => {
    const blocks = buildComputeMetricBlocks(
      makeSnapshot({ cpuTempC: 0, gpuTempC: 0, cpuUtilPct: 108, gpuUtilPct: -5 })
    );
    expect(blocks[0]).toMatchObject({
      loadText: '100%',
      tempText: '—',
      hasTemp: false,
    });
    expect(blocks[1]).toMatchObject({
      loadText: '0%',
      tempText: '—',
      hasTemp: false,
    });
  });

  it('reconciles CPU + GPU + display + peripheral + system watts to wallWatts', () => {
    const snap = makeSnapshot();
    const sumParts =
      snap.cpuWatts +
      snap.gpuWatts +
      snap.displayWatts +
      snap.peripheralWatts +
      snap.categoryWatts.system;
    expect(sumParts).toBeCloseTo(snap.wallWatts, 1);
  });
});
