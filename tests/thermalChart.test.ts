import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { TemperatureChart } from '../src/components/TemperatureChart';
import type { LiveSnapshot, ThermalSample } from '../src/types/telemetry';
import { nearestSample, selectedSampleIndex, thermalBounds, thermalSegments } from '../src/lib/thermalChart';

const samples: ThermalSample[] = [
  { ts: 1_000, cpuC: null, gpuC: 78 },
  { ts: 1_250, cpuC: 76.5, gpuC: 64 },
  { ts: 1_500, cpuC: 74.1, gpuC: null },
  { ts: 2_000, cpuC: 72, gpuC: 63 },
  { ts: 61_000, cpuC: null, gpuC: 67 },
];

function render(points: ThermalSample[], overrides: Partial<LiveSnapshot> = {}) {
  const snapshot = {
    thermalHistory: { samples: points, cpuSource: 'intel-msr', gpuSource: 'nvml' },
    ...overrides,
  } as LiveSnapshot;
  return renderToStaticMarkup(createElement(TemperatureChart, { snapshot }));
}

describe('Linh kiện thermal chart', () => {
  it('positions real samples by time and never connects a missing reading or a sleep gap', () => {
    const limits = thermalBounds(samples);
    const gpu = thermalSegments(samples, 'gpuC', limits);
    expect(gpu.map(run => run.length)).toEqual([2, 1, 1]);
    expect(gpu[0][0]).toEqual({ x: 0, y: 22 / 80 });
    expect(gpu[0][1].x).toBeCloseTo(250 / 60_000, 12);
    expect(gpu[0][1].y).toBe(36 / 80);
    expect(gpu[2][0].x).toBe(1);
    expect(thermalSegments(samples, 'cpuC', limits).map(r => r.length)).toEqual([3]);
    expect(thermalSegments([{ ts: 1, cpuC: 0, gpuC: null }], 'cpuC', limits)).toEqual([]);
  });

  it('snaps inspection to real timestamps and holds the same sample across incoming ticks', () => {
    expect(nearestSample(samples, 0.004).ts).toBe(1250);
    expect(nearestSample(samples, 1).ts).toBe(61000);
    expect(selectedSampleIndex(samples, null)).toBe(4);
    expect(selectedSampleIndex(samples.slice(1), 1500)).toBe(1);
    expect(selectedSampleIndex(samples.slice(1), 1000)).toBe(0);
  });

  it('labels both traces, axes and keyboard inspection without inventing unavailable readings', () => {
    const html = render(samples);
    expect(html).toContain('Nhiệt độ CPU và GPU');
    expect(html).toContain('−60 s');
    expect(html).toContain('100 °C');
    expect(html).toContain('role="slider"');
    expect(html).toContain('CPU — · GPU 67 °C');
    expect(html).toContain('NVML');
    expect(html).toContain('stroke-dasharray="6 4"');
    expect(html).not.toMatch(/NaN|Infinity|[CQ][\d.]+,/);
  });

  it('renders an isolated measurement as a point, and never carries old history across reset', () => {
    const cpuOnly = render([{ ts: 1, cpuC: 62.5, gpuC: null }]);
    expect(cpuOnly).toContain('62,5 °C');
    expect(cpuOnly).toContain('GPU —');
    expect(cpuOnly).toContain('left:100%');
    expect(cpuOnly).not.toContain('<path');
    const empty = render([], { cpuTempSource: 'acpi-zone', cpuTempC: 52 });
    expect(empty).toContain('Chỉ có vùng ACPI');
    expect(empty).toContain('Chưa có dữ liệu');
    expect(empty).not.toContain('52 °C');
    expect(empty).not.toContain('role="slider"');
    expect(render([{ ts: 1, cpuC: null, gpuC: 70 }], {
      cpuTempSource: 'shm-intel-msr', cpuTempAgeMs: 4900,
    })).toContain('Mẫu đã cũ');
  });
});
