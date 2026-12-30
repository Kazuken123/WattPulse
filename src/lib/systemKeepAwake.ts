import type { ComputeProcessSample, IdleAutomationPolicy } from '../types/telemetry';

const MIN_SAMPLE_GAP_MS = 1_000;
const MAX_SAMPLE_GAP_MS = 5_000;
const RELEASE_GRACE_MS = 10_000;
const ACTIVE_PCT = 8;

export function systemKeepAwakeEnabled(
  policy: Pick<IdleAutomationPolicy, 'enabled' | 'keepSystemAwakeForCompute' | 'dryRun'>,
): boolean {
  return policy.enabled && policy.keepSystemAwakeForCompute && !policy.dryRun;
}

function isActive(sample: ComputeProcessSample): boolean {
  const loaded = (pct: number) => pct >= ACTIVE_PCT && pct <= 100;
  switch (sample.exeName) {
    case 'ollama.exe':
    case 'ollama_llama_server.exe':
    case 'llama-server.exe':
    case 'llmster.exe':
      return loaded(sample.cpuPct) || loaded(sample.gpuComputePct);
    case 'handbrakecli.exe':
      return loaded(sample.cpuPct) || loaded(sample.gpuEncodePct);
    case 'blender.exe':
      return loaded(sample.gpuComputePct);
    case 'ffmpeg.exe':
      return loaded(sample.gpuEncodePct);
    default:
      return false;
  }
}

export interface SystemKeepAwakeState {
  previousMs: number;
  previousActive: string[];
  lastConfirmedMs: number | null;
}

export function evaluateSystemKeepAwake(
  previous: SystemKeepAwakeState | null,
  enabled: boolean,
  nowMs: number,
  samples: readonly ComputeProcessSample[],
): { state: SystemKeepAwakeState | null; leaseMs: number } {
  if (!enabled) return { state: null, leaseMs: 0 };
  const gapMs = previous ? nowMs - previous.previousMs : 0;
  const continuous = gapMs >= MIN_SAMPLE_GAP_MS && gapMs <= MAX_SAMPLE_GAP_MS ? previous : null;
  const active = samples.flatMap(sample => {
    const creation = sample.creationFiletime;
    if (!Number.isInteger(sample.pid) || sample.pid <= 0 || sample.pid > 0xffff_ffff ||
        typeof creation !== 'string' || creation.length !== 16 ||
        !/^[0-9a-f]{16}$/.test(creation) || creation === '0000000000000000' || !isActive(sample)) {
      return [];
    }
    return [`${sample.pid}:${sample.exeName}:${creation}`];
  });
  const confirmed = continuous && active.some(process => continuous.previousActive.includes(process));
  const lastConfirmedMs = confirmed ? nowMs : continuous?.lastConfirmedMs ?? null;
  const leaseMs = lastConfirmedMs === null
    ? 0
    : Math.min(MAX_SAMPLE_GAP_MS, Math.max(0, RELEASE_GRACE_MS - (nowMs - lastConfirmedMs)));
  return { state: { previousMs: nowMs, previousActive: active, lastConfirmedMs }, leaseMs };
}
