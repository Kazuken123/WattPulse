import type {
  BaselineProfileState,
  DayRecord,
  PowerModeId,
  SavingsCalibrationSource,
  WorkloadBucketId,
  WorkloadBucketStats,
} from '../types/telemetry';
import { canonicalizeAppIdentity } from './appCatalog';

export interface WorkloadBucketMeta {
  id: WorkloadBucketId;
  label: string;
  shortLabel: string;
  description: string;
}

export const WORKLOAD_BUCKETS: WorkloadBucketMeta[] = [
  {
    id: 'afk-idle',
    label: 'Chờ / AFK',
    shortLabel: 'AFK',
    description: 'Không đụng chuột phím, CPU & GPU < 10%',
  },
  {
    id: 'desktop-light',
    label: 'Làm việc nhẹ',
    shortLabel: 'Nhẹ',
    description: 'Lướt web, code, ứng dụng nền (CPU < 25%, GPU < 20%)',
  },
  {
    id: 'game-menu-idle',
    label: 'Game đứng menu / Idle 3D',
    shortLabel: 'Menu 3D',
    description: 'Đứng sảnh / menu game nhẹ (GPU 20–55%)',
  },
  {
    id: 'game-medium',
    label: 'Tải vừa / Khám phá',
    shortLabel: 'Tải vừa',
    description: 'Đi map game nhẹ, dựng hình vừa (GPU 55–82% hoặc CPU 35–70%)',
  },
  {
    id: 'game-heavy',
    label: 'Chiến đấu / Tải nặng',
    shortLabel: 'Combat nặng',
    description: 'Đánh boss, combat nặng, full load (GPU ≥ 82% hoặc CPU ≥ 70%)',
  },
];

export function getWorkloadBucketLabel(id: WorkloadBucketId): string {
  return WORKLOAD_BUCKETS.find((b) => b.id === id)?.label ?? id;
}

export function createEmptyBaselineProfile(setupStartedDateKey?: string | null): BaselineProfileState {
  return {
    setupStartedDateKey: setupStartedDateKey ?? null,
    buckets: {},
    setupBuckets: {},
    appBuckets: {},
    lastCalibration: null,
  };
}

/**
 * Classifies a live hardware tick into one of 5 physical workload states so that
 * e.g. ZZZ Idle Menu (GPU ~25-40%) is ONLY compared against ZZZ Idle Menu without setup,
 * NEVER against ZZZ Boss Combat (GPU ~90%+).
 */
export function classifyWorkloadBucket(params: {
  cpuUtilPct: number;
  gpuUtilPct: number;
  userActive: boolean;
  foregroundAppKey?: string;
}): WorkloadBucketId {
  const cpu = Math.max(0, Math.min(100, params.cpuUtilPct || 0));
  const gpu = Math.max(0, Math.min(100, params.gpuUtilPct || 0));

  if (gpu >= 82 || cpu >= 70) return 'game-heavy';
  if (gpu >= 55 || cpu >= 35) return 'game-medium';
  if (gpu >= 20) return 'game-menu-idle';

  // Foreground game with low GPU load (< 20%, e.g. minimized/static menu screen) still belongs to game-menu-idle
  if (params.foregroundAppKey) {
    const canon = canonicalizeAppIdentity(params.foregroundAppKey);
    if (canon?.isGame) return 'game-menu-idle';
  }

  if (!params.userActive && cpu < 10 && gpu < 10) return 'afk-idle';
  return 'desktop-light';
}

export interface TelemetryPoint {
  wallWatts: number;
  cpuWatts: number;
  gpuWatts: number;
  displayWatts: number;
  cpuUtilPct: number;
  gpuUtilPct: number;
  ts: number;
}

function mergeStats(prev: WorkloadBucketStats | undefined, sample: TelemetryPoint): WorkloadBucketStats {
  if (!prev || prev.samples <= 0) {
    return {
      avgWallWatts: sample.wallWatts,
      avgCpuWatts: sample.cpuWatts,
      avgGpuWatts: sample.gpuWatts,
      avgDisplayWatts: sample.displayWatts,
      avgCpuUtil: sample.cpuUtilPct,
      avgGpuUtil: sample.gpuUtilPct,
      samples: 1,
      lastUpdatedTs: sample.ts,
    };
  }
  const nextSamples = prev.samples + 1;
  // Adaptive EWMA: learns quickly on first ~30 samples, then tracks long-term drift smoothly
  const alpha = Math.max(0.025, 1 / Math.min(nextSamples, 40));
  const mix = (oldVal: number, newVal: number) => oldVal * (1 - alpha) + newVal * alpha;

  return {
    avgWallWatts: mix(prev.avgWallWatts, sample.wallWatts),
    avgCpuWatts: mix(prev.avgCpuWatts, sample.cpuWatts),
    avgGpuWatts: mix(prev.avgGpuWatts, sample.gpuWatts),
    avgDisplayWatts: mix(prev.avgDisplayWatts, sample.displayWatts),
    avgCpuUtil: mix(prev.avgCpuUtil, sample.cpuUtilPct),
    avgGpuUtil: mix(prev.avgGpuUtil, sample.gpuUtilPct),
    samples: nextSamples,
    lastUpdatedTs: sample.ts,
  };
}

/**
 * Records a real unoptimized baseline tick (Tự do / 180Hz / monitor ON / no mitigated apps)
 * into both global workload-bucket stats and per-(appKey|bucket) stats.
 */
const MAX_SANE_OBSERVED_WALL_WATTS = 2500;

export function observeBaselineSample(
  profile: BaselineProfileState,
  bucketId: WorkloadBucketId,
  appKey: string | undefined,
  sample: TelemetryPoint
): void {
  if (
    !Number.isFinite(sample.wallWatts) ||
    sample.wallWatts < 20 ||
    sample.wallWatts > MAX_SANE_OBSERVED_WALL_WATTS
  ) {
    return;
  }

  profile.buckets[bucketId] = mergeStats(profile.buckets[bucketId], sample);

  if (appKey) {
    const abKey = `${appKey}|${bucketId}`;
    profile.appBuckets[abKey] = mergeStats(profile.appBuckets[abKey], sample);
    // Keep appBuckets bounded to 60 most recently updated keys
    const keys = Object.keys(profile.appBuckets);
    if (keys.length > 60) {
      keys.sort((a, b) => (profile.appBuckets[a]?.lastUpdatedTs ?? 0) - (profile.appBuckets[b]?.lastUpdatedTs ?? 0));
      for (let i = 0; i < keys.length - 60; i++) {
        delete profile.appBuckets[keys[i]];
      }
    }
  }
}

/**
 * Records a real measured tick while power-saving setup is active (for apples-to-apples
 * per-bucket table comparison in the UI).
 */
export function observeSetupSample(
  profile: BaselineProfileState,
  bucketId: WorkloadBucketId,
  sample: TelemetryPoint
): void {
  if (
    !Number.isFinite(sample.wallWatts) ||
    sample.wallWatts < 20 ||
    sample.wallWatts > MAX_SANE_OBSERVED_WALL_WATTS
  ) {
    return;
  }
  profile.setupBuckets[bucketId] = mergeStats(profile.setupBuckets[bucketId], sample);
}

function monitorHzFactor(hz: number): number {
  if (hz >= 240) return 1.24;
  if (hz >= 165) return 1.18;
  if (hz >= 120) return 1.1;
  return 1.0;
}

export interface MitigatedAppDeltaInput {
  preWatts: number;
  liveWatts: number;
  kind: 'eco' | 'freeze';
}

export interface TickSavingsEvaluation {
  bucketId: WorkloadBucketId;
  bucketLabel: string;
  calibrationSource: SavingsCalibrationSource;
  baselineWallWatts: number;
  savedWattsTotal: number;
  modeAndHzWatts: number;
  appMitigationWatts: number;
  monitorOffWatts: number;
}

const MIN_CALIBRATED_SAMPLES = 6;

/**
 * Evaluates exact instantaneous power savings (Watts) at the current tick by comparing
 * actual wall draw against the workload-matched "No Setup" (Freedom / Max Hz / Monitor ON / Unthrottled) counterfactual.
 *
 * Honesty invariants:
 * 1. If Freedom mode + native max Hz + monitor ON + zero mitigated apps -> ALWAYS 0 W saved.
 * 2. ZZZ Idle Menu is compared ONLY against game-menu-idle baseline adjusted for exact (cpu%, gpu%),
 *    NEVER against ZZZ Combat or yesterday's raw total.
 * 3. No double counting between empirical baseline delta and individual component levers.
 */
export function evaluateTickSavings(params: {
  actualWallWatts: number;
  cpuWatts: number;
  gpuWatts: number;
  displayWatts: number;
  cpuUtilPct: number;
  gpuUtilPct: number;
  userActive: boolean;
  foregroundAppKey?: string;
  psuEfficiency: number;
  effectiveMode: PowerModeId;
  activePowerPlan: 'high' | 'balanced' | 'saver';
  currentRefreshHz: number;
  maxRefreshHz: number;
  monitorOffBySaver: boolean;
  expectedMonitorOnWatts: number;
  mitigatedApps: MitigatedAppDeltaInput[];
  profile: BaselineProfileState;
}): TickSavingsEvaluation {
  const {
    actualWallWatts,
    cpuWatts,
    displayWatts,
    cpuUtilPct,
    gpuUtilPct,
    userActive,
    foregroundAppKey,
    psuEfficiency,
    effectiveMode,
    activePowerPlan,
    currentRefreshHz,
    maxRefreshHz,
    monitorOffBySaver,
    expectedMonitorOnWatts,
    mitigatedApps,
    profile,
  } = params;

  const bucketId = classifyWorkloadBucket({ cpuUtilPct, gpuUtilPct, userActive, foregroundAppKey });
  const bucketLabel = getWorkloadBucketLabel(bucketId);
  const eff = Math.max(0.75, Math.min(0.98, psuEfficiency || 0.9));

  // 1. Direct physical savings from mitigated background apps (real pre-mitigation W minus live W)
  let rawAppMitigationW = 0;
  for (const m of mitigatedApps) {
    const delta = Math.max(0, m.preWatts - Math.max(0, m.liveWatts));
    rawAppMitigationW += delta;
  }

  // 2. Direct physical savings from AFK Auto-Monitor-Off
  const rawMonitorOffW = monitorOffBySaver
    ? Math.max(0, (expectedMonitorOnWatts > 5 ? expectedMonitorOnWatts : 45) - displayWatts)
    : 0;

  // 3. Check whether Power Mode / Refresh Rate lever is actively reducing draw right now
  const safeMaxHz = Math.max(60, maxRefreshHz || currentRefreshHz || 60);
  const safeCurHz = Math.max(50, currentRefreshHz || safeMaxHz);
  const hzReduced = !monitorOffBySaver && safeCurHz < safeMaxHz - 5;
  const planReduced = effectiveMode !== 'freedom' && activePowerPlan !== 'high';
  const modeLeverActive = effectiveMode !== 'freedom' && (hzReduced || planReduced);

  // Strict honesty guard: when running completely unoptimized (Freedom / Game-Boost, max Hz, screen ON, no throttled apps)
  if (!modeLeverActive && rawAppMitigationW < 0.2 && rawMonitorOffW < 1) {
    return {
      bucketId,
      bucketLabel,
      calibrationSource: 'at-baseline',
      baselineWallWatts: actualWallWatts,
      savedWattsTotal: 0,
      modeAndHzWatts: 0,
      appMitigationWatts: 0,
      monitorOffWatts: 0,
    };
  }

  // 4. Component-level conservative physical estimate for Mode + Hz (used when bucket isn't yet calibrated)
  let componentModeAndHzW = 0;
  if (hzReduced) {
    const curFactor = monitorHzFactor(safeCurHz);
    const maxFactor = monitorHzFactor(safeMaxHz);
    const monW = Math.max(15, displayWatts);
    // Panel refresh scanout wattage delta
    componentModeAndHzW += Math.max(0, monW * (maxFactor / curFactor - 1));
    // Discrete GPU display-engine/idle-clock overhead drop at lower refresh rate (higher when not already GPU-saturated)
    const hzSpanFrac = Math.min(1, (safeMaxHz - safeCurHz) / 120);
    const gpuDisplayHeadroom = gpuUtilPct < 60 ? 5.5 : 2.0;
    componentModeAndHzW += (gpuDisplayHeadroom * hzSpanFrac) / eff;
  }
  if (planReduced) {
    // Power plan CPU voltage/clock savings scaled directly by real RAPL CPU draw (never a flat constant!)
    const cpuPlanFactor =
      activePowerPlan === 'saver'
        ? bucketId === 'game-heavy'
          ? 0.08
          : 0.16
        : bucketId === 'game-heavy'
          ? 0.03
          : 0.07;
    componentModeAndHzW += (Math.max(0, cpuWatts) * cpuPlanFactor) / eff;
  }

  // 5. Check for real empirical Freedom/180Hz baseline in the EXACT same (appKey|bucket) or workload bucket!
  // Only compare empirically when actual GPU/CPU load is genuinely comparable to the baseline bucket
  // (prevents a 12%-GPU CPU build from claiming phantom savings against a 97%-GPU game baseline).
  const isLoadComparable = (r: WorkloadBucketStats) =>
    Math.abs(gpuUtilPct - r.avgGpuUtil) <= 25 && Math.abs(cpuUtilPct - r.avgCpuUtil) <= 30;
  const appBucketKey = foregroundAppKey ? `${foregroundAppKey}|${bucketId}` : '';
  const appRef = appBucketKey ? profile.appBuckets[appBucketKey] : undefined;
  const globalRef = profile.buckets[bucketId];

  const chosenRef =
    appRef && appRef.samples >= MIN_CALIBRATED_SAMPLES && isLoadComparable(appRef)
      ? { ref: appRef, source: 'app-bucket-calibrated' as const }
      : globalRef && globalRef.samples >= MIN_CALIBRATED_SAMPLES && isLoadComparable(globalRef)
        ? { ref: globalRef, source: 'bucket-calibrated' as const }
        : null;

  let savedWattsTotal = rawMonitorOffW + rawAppMitigationW + componentModeAndHzW;
  let calibrationSource: SavingsCalibrationSource = 'sensor-component';

  if (chosenRef) {
    calibrationSource = chosenRef.source;
    const ref = chosenRef.ref;
    // Continuous sub-bucket load adjustment: eliminates drift inside the same bucket
    // (e.g. ZZZ Idle Menu at 24% GPU vs baseline mean at 38% GPU).
    const cpuSlopeW = 0.55; // ~55W across 100% CPU utilization on desktop 65W TDP CPU
    const gpuSlopeW = 0.95; // ~95W across 100% GPU utilization on desktop discrete GPU
    const loadShiftW =
      (cpuUtilPct - ref.avgCpuUtil) * cpuSlopeW + (gpuUtilPct - ref.avgGpuUtil) * gpuSlopeW;
    const clampedLoadShift = Math.max(-35, Math.min(35, loadShiftW));

    const expectedNoSetupWithScreenOnW = Math.max(
      actualWallWatts,
      ref.avgWallWatts + clampedLoadShift
    );
    const empiricalDeltaW = Math.max(0, expectedNoSetupWithScreenOnW - actualWallWatts);

    // Physical ceiling so transient 1-second sensor spikes never exaggerate savings
    const physicalCeilingW = rawMonitorOffW + rawAppMitigationW + 75;
    // Floor ensures directly measured monitor-off or frozen-app savings are respected cleanly
    const directMeasuredFloorW = rawMonitorOffW + rawAppMitigationW * 0.85;

    savedWattsTotal = Math.max(
      directMeasuredFloorW,
      Math.min(physicalCeilingW, empiricalDeltaW)
    );
  }

  // 6. Clean non-overlapping decomposition across the 3 levers so parts always sum to savedWattsTotal
  const r1 = (v: number) => Math.round(v * 10) / 10;
  const savedTotalR = r1(savedWattsTotal);
  const monOffR = Math.min(savedTotalR, r1(Math.min(savedWattsTotal, rawMonitorOffW)));
  const remAfterMonR = Math.max(0, r1(savedTotalR - monOffR));
  const appMitR = Math.min(remAfterMonR, r1(Math.min(Math.max(0, savedWattsTotal - rawMonitorOffW), rawAppMitigationW)));
  const modeHzR = Math.max(0, r1(remAfterMonR - appMitR));

  return {
    bucketId,
    bucketLabel,
    calibrationSource,
    baselineWallWatts: r1(actualWallWatts + savedWattsTotal),
    savedWattsTotal: savedTotalR,
    modeAndHzWatts: modeHzR,
    appMitigationWatts: appMitR,
    monitorOffWatts: monOffR,
  };
}

export interface HistoricalBeforeAfterComparison {
  hasPreSetupData: boolean;
  preSetupDays: number;
  preSetupAvgWatts: number;
  preSetupAvgDailyKwh: number;
  preSetupRangeLabel: string;
  postSetupDays: number;
  postSetupAvgWatts: number;
  postSetupAvgDailyKwh: number;
  wattDelta: number; // positive means current average W is lower than pre-setup history
  wattDeltaPct: number;
}

/**
 * Compares real historical pre-setup days (e.g. Event Log / SRUM days before WattPulse optimization started)
 * against post-setup live days so the user can inspect raw before-vs-after history alongside
 * the workload-normalized counterfactual savings.
 */
export function computeHistoricalBeforeAfter(
  days: DayRecord[],
  setupStartedDateKey?: string | null
): HistoricalBeforeAfterComparison {
  const validDays = days
    .filter((d) => d.samples > 0 && d.kwh > 0.02)
    .sort((a, b) => a.date.localeCompare(b.date));

  if (validDays.length === 0) {
    return {
      hasPreSetupData: false,
      preSetupDays: 0,
      preSetupAvgWatts: 0,
      preSetupAvgDailyKwh: 0,
      preSetupRangeLabel: '',
      postSetupDays: 0,
      postSetupAvgWatts: 0,
      postSetupAvgDailyKwh: 0,
      wattDelta: 0,
      wattDeltaPct: 0,
    };
  }

  // Split into pre-setup (eventlog/srum days before setupStartedDateKey) and post-setup (live/mixed days)
  const cutoff = setupStartedDateKey || validDays.find((d) => d.source === 'mixed' || d.source === 'live')?.date;
  const preDays = cutoff
    ? validDays.filter((d) => d.date < cutoff)
    : [];
  const postDays = cutoff
    ? validDays.filter((d) => d.date >= cutoff)
    : validDays;

  const avgWattsOf = (list: DayRecord[]) => {
    const totalKwh = list.reduce((a, d) => a + d.kwh, 0);
    const totalActiveSec = list.reduce((a, d) => a + d.activeSec, 0);
    if (totalActiveSec > 0 && totalKwh > 0) {
      return (totalKwh * 3_600_000) / totalActiveSec;
    }
    const sumW = list.reduce((a, d) => a + d.sumWatts, 0);
    const sumSamples = list.reduce((a, d) => a + d.samples, 0);
    return sumSamples > 0 ? sumW / sumSamples : 0;
  };
  const avgKwhOf = (list: DayRecord[]) =>
    list.length > 0 ? list.reduce((a, d) => a + d.kwh, 0) / list.length : 0;

  const preAvgW = avgWattsOf(preDays);
  const postAvgW = avgWattsOf(postDays);
  const wattDelta = preAvgW > 0 && postAvgW > 0 ? preAvgW - postAvgW : 0;
  const wattDeltaPct = preAvgW > 0 ? (wattDelta / preAvgW) * 100 : 0;

  const fmtShort = (k: string) => `${k.slice(8, 10)}/${k.slice(5, 7)}`;
  const preRangeLabel =
    preDays.length > 1
      ? `${fmtShort(preDays[0].date)} – ${fmtShort(preDays[preDays.length - 1].date)}`
      : preDays.length === 1
        ? fmtShort(preDays[0].date)
        : '';

  return {
    hasPreSetupData: preDays.length > 0,
    preSetupDays: preDays.length,
    preSetupAvgWatts: Math.round(preAvgW * 10) / 10,
    preSetupAvgDailyKwh: avgKwhOf(preDays),
    preSetupRangeLabel: preRangeLabel,
    postSetupDays: postDays.length,
    postSetupAvgWatts: Math.round(postAvgW * 10) / 10,
    postSetupAvgDailyKwh: avgKwhOf(postDays),
    wattDelta: Math.round(wattDelta * 10) / 10,
    wattDeltaPct: Math.round(wattDeltaPct * 10) / 10,
  };
}
