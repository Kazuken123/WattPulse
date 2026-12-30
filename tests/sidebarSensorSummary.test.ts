import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import {
  buildComputeMetricBlocks,
  SidebarSensorSummary,
} from '../src/components/SidebarSensorSummary';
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

  it('renders raw legitimate GPU temperature steps with exact rounding and zero smoothing or clamping', () => {
    const stepOneBefore = buildComputeMetricBlocks(makeSnapshot({ gpuTempC: 81.0 }));
    const stepOneAfter = buildComputeMetricBlocks(makeSnapshot({ gpuTempC: 67.0 }));
    expect(stepOneBefore[1].tempText).toBe('81°C');
    expect(stepOneAfter[1].tempText).toBe('67°C');

    const stepTwoBefore = buildComputeMetricBlocks(makeSnapshot({ gpuTempC: 76.0 }));
    const stepTwoAfter = buildComputeMetricBlocks(makeSnapshot({ gpuTempC: 64.0 }));
    expect(stepTwoBefore[1].tempText).toBe('76°C');
    expect(stepTwoAfter[1].tempText).toBe('64°C');
  });

  it('marks acpi-zone CPU fallback as muted and explicitly distinguishes it from CPU package temperature', () => {
    const [cpuBlock] = buildComputeMetricBlocks(
      makeSnapshot({
        cpuTempC: 45.6,
        cpuTempSource: 'acpi-zone',
      })
    );

    expect(cpuBlock.tempText).toBe('46°C');
    expect(cpuBlock.hasTemp).toBe(true);
    expect(cpuBlock.tempMuted).toBe(true);
    expect(cpuBlock.tempSourceNote).toBe('ACPI');
    expect(cpuBlock.tempTitle).toBe('Nhiệt độ vùng ACPI (dự phòng, không phải gói CPU): 46°C');
    expect(cpuBlock.tempTitle).not.toMatch(/^Nhiệt độ gói CPU:/);
  });

  it('exposes sample age and mutes stale SHM CPU package temperature while keeping fresh SHM unmuted', () => {
    const [staleBlock] = buildComputeMetricBlocks(
      makeSnapshot({
        cpuTempC: 63.4,
        cpuTempSource: 'shm-intel-msr',
        cpuTempAgeMs: 6200,
      })
    );
    expect(staleBlock.tempText).toBe('63°C');
    expect(staleBlock.tempMuted).toBe(true);
    expect(staleBlock.tempSourceNote).toBe('6s');
    expect(staleBlock.tempTitle).toBe('Nhiệt độ gói CPU (mẫu cách đây 6 giây): 63°C');

    const [freshBlock] = buildComputeMetricBlocks(
      makeSnapshot({
        cpuTempC: 63.4,
        cpuTempSource: 'shm-intel-msr',
        cpuTempAgeMs: 850,
      })
    );
    expect(freshBlock.tempText).toBe('63°C');
    expect(freshBlock.tempMuted).toBe(false);
    expect(freshBlock.tempSourceNote).toBeUndefined();
    expect(freshBlock.tempTitle).toBe('Nhiệt độ gói CPU: 63°C');
    const [amdBoundaryStale] = buildComputeMetricBlocks(
      makeSnapshot({
        cpuTempC: 58.0,
        cpuTempSource: 'shm-amd-smn',
        cpuTempAgeMs: 4000,
      })
    );
    expect(amdBoundaryStale.tempMuted).toBe(true);
    expect(amdBoundaryStale.tempSourceNote).toBe('4s');
    expect(amdBoundaryStale.tempTitle).toBe('Nhiệt độ gói CPU (mẫu cách đây 4 giây): 58°C');
  });

  it('preserves NVML GPU temperature provenance under partial power failure and renders unavailable GPU load as em-dash', () => {
    const [, gpuPartialPowerUnavailableUtil] = buildComputeMetricBlocks(
      makeSnapshot({
        gpuSensorReal: false,
        gpuTempC: 66.6,
        gpuTempSource: 'nvml',
        gpuUtilPct: 0,
        gpuUtilSource: 'unavailable',
      })
    );
    expect(gpuPartialPowerUnavailableUtil.tempText).toBe('67°C');
    expect(gpuPartialPowerUnavailableUtil.hasTemp).toBe(true);
    expect(gpuPartialPowerUnavailableUtil.tempTitle).toBe('Nhiệt độ GPU (NVML): 67°C');
    expect(gpuPartialPowerUnavailableUtil.loadText).toBe('—');

    const [, gpuIdleNvml] = buildComputeMetricBlocks(
      makeSnapshot({
        gpuSensorReal: false,
        gpuTempC: 44.2,
        gpuTempSource: 'nvml',
        gpuUtilPct: 0,
        gpuUtilSource: 'nvml',
      })
    );
    expect(gpuIdleNvml.tempText).toBe('44°C');
    expect(gpuIdleNvml.tempTitle).toBe('Nhiệt độ GPU (NVML): 44°C');
    expect(gpuIdleNvml.loadText).toBe('0%');

    const [, gpuDrmHwmon] = buildComputeMetricBlocks(
      makeSnapshot({
        gpuTempC: 51.4,
        gpuTempSource: 'hwmon',
        gpuUtilPct: 0,
        gpuUtilSource: 'drm',
      })
    );
    expect(gpuDrmHwmon.tempText).toBe('51°C');
    expect(gpuDrmHwmon.tempTitle).toBe('Nhiệt độ GPU (hwmon): 51°C');
    expect(gpuDrmHwmon.loadText).toBe('0%');

    const [, gpuPdhMatched] = buildComputeMetricBlocks(
      makeSnapshot({
        gpuTempC: 0,
        gpuTempSource: 'none',
        gpuUtilPct: 44.2,
        gpuUtilSource: 'pdh-matched',
      })
    );
    expect(gpuPdhMatched.tempText).toBe('—');
    expect(gpuPdhMatched.hasTemp).toBe(false);
    expect(gpuPdhMatched.loadText).toBe('44%');
  });

  it('retains compact sidebar UI hooks alongside thermal provenance, staleness, and unavailable GPU load markup', () => {
    const acpiHtml = renderToStaticMarkup(
      createElement(SidebarSensorSummary, {
        snapshot: makeSnapshot({
          cpuTempC: 45.6,
          cpuTempSource: 'acpi-zone',
          gpuTempC: 66.6,
          gpuTempSource: 'nvml',
          gpuUtilPct: 0,
          gpuUtilSource: 'unavailable',
        }),
      })
    );

    expect(acpiHtml).toContain('sidebar-sensor-watts');
    expect(acpiHtml).toContain('sidebar-sensor-compute');
    expect(acpiHtml).toContain('sidebar-compute-card');
    expect(acpiHtml).toContain('sidebar-sensor-secondary');
    expect(acpiHtml).toContain('sidebar-sensor-tariff');
    expect(acpiHtml).toContain('mt-0.5 font-semibold');
    expect(acpiHtml).toContain('·ACPI');
    expect(acpiHtml).toContain('Nhiệt độ vùng ACPI (dự phòng, không phải gói CPU): 46°C');
    expect(acpiHtml).toContain('text-[var(--text-secondary)]');
    expect(acpiHtml).toContain('Nhiệt độ GPU (NVML): 67°C');
    expect(acpiHtml).toContain('>—</dd>');

    const staleHtml = renderToStaticMarkup(
      createElement(SidebarSensorSummary, {
        snapshot: makeSnapshot({
          cpuTempC: 63.4,
          cpuTempSource: 'shm-intel-msr',
          cpuTempAgeMs: 6200,
        }),
      })
    );
    expect(staleHtml).toContain('·6s');
    expect(staleHtml).toContain('Nhiệt độ gói CPU (mẫu cách đây 6 giây): 63°C');
    expect(staleHtml).toContain('mt-0.5 font-semibold');
  });
});
