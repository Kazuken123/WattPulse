import type { ThermalSample } from '../types/telemetry';

export const WINDOW_MS = 60_000;
export const MAX_GAP_MS = 4_500;
type Limits = [number, number];
export type Channel = 'cpuC' | 'gpuC';

// Shared with thermal_history.rs. Keep ordinary readings on a stable scale.
export function thermalBounds(samples: ThermalSample[]): Limits {
  let low = 20;
  let high = 100;
  for (const { cpuC, gpuC } of samples) {
    for (const c of [cpuC, gpuC]) {
      if (c == null || !Number.isFinite(c)) continue;
      low = Math.min(low, c);
      high = Math.max(high, c);
    }
  }
  return [Math.floor(low / 20) * 20, Math.ceil(high / 20) * 20];
}

export function projectTemperature(ageMs: number, c: number, [low, high]: Limits) {
  return { x: 1 - ageMs / WINDOW_MS, y: (high - c) / (high - low) };
}

export function thermalSegments(samples: ThermalSample[], key: Channel, limits: Limits) {
  const end = samples.at(-1)?.ts ?? 0;
  const segments: { x: number; y: number }[][] = [];
  let previous: number | undefined;
  for (const sample of samples) {
    const c = sample[key];
    const age = end - sample.ts;
    if (c == null || !Number.isFinite(c) || c <= 0 || age > WINDOW_MS || age < 0) {
      previous = undefined;
      continue;
    }
    if (previous == null || sample.ts <= previous || sample.ts - previous > MAX_GAP_MS) {
      segments.push([]);
    }
    segments[segments.length - 1].push(projectTemperature(age, c, limits));
    previous = sample.ts;
  }
  return segments;
}

export function selectedSampleIndex(samples: ThermalSample[], ts: number | null) {
  if (ts == null) return samples.length - 1;
  const index = samples.findIndex(s => s.ts >= ts);
  return index < 0 ? samples.length - 1 : index;
}

export function nearestSample(samples: ThermalSample[], fraction: number) {
  const target = samples[samples.length - 1].ts - WINDOW_MS * (1 - fraction);
  return samples.reduce((best, sample) =>
    Math.abs(sample.ts - target) < Math.abs(best.ts - target) ? sample : best
  );
}
