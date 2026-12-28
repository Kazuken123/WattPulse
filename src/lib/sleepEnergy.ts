import type { CategoryWatts, SleepTrackingSettings } from '../types/telemetry';

export type SleepState = 'S3' | 'S0ix' | 'S4';
export type PlugCounterKind = 'lifetime' | 'daily';

export const DEFAULT_DESKTOP_S3_WATTS = 3.5;
export const DEFAULT_DESKTOP_S0IX_WATTS = 6.5;
export const DEFAULT_LAPTOP_AC_S3_WATTS = 1.2;
export const DEFAULT_LAPTOP_AC_S0IX_WATTS = 2.2;

export const DESKTOP_SLEEP_MIN_WATTS = 0.5;
export const DESKTOP_SLEEP_MAX_WATTS = 25.0;
export const LAPTOP_SLEEP_MIN_WATTS = 0.3;
export const LAPTOP_SLEEP_MAX_WATTS = 10.0;

export const DEFAULT_EXT_MONITOR_STANDBY_WATTS = 0.5;
export const MAX_EXT_MONITOR_STANDBY_WATTS = 3.0;
export const MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS = 15.0;

export const LAPTOP_CHARGER_EFFICIENCY = 0.88;
export const SMART_PLUG_CALIBRATION_ALPHA = 0.2;
export const SMART_PLUG_CALIBRATION_MIN_SEC = 1800.0;

export const DEFAULT_SLEEP_TRACKING_SETTINGS: SleepTrackingSettings = {
  enabled: true,
  customPcSleepWatts: null,
  calibratedPcSleepWatts: null,
  externalMonitorStandbyWatts: DEFAULT_EXT_MONITOR_STANDBY_WATTS,
  otherStripWatts: 0.0,
};

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

export function sleepPcWattBounds(isLaptop: boolean): [number, number] {
  return isLaptop
    ? [LAPTOP_SLEEP_MIN_WATTS, LAPTOP_SLEEP_MAX_WATTS]
    : [DESKTOP_SLEEP_MIN_WATTS, DESKTOP_SLEEP_MAX_WATTS];
}

export function defaultPcSleepWatts(state: SleepState, isLaptop: boolean): number {
  if (state === 'S4') return 0.0;
  if (isLaptop) {
    return state === 'S0ix' ? DEFAULT_LAPTOP_AC_S0IX_WATTS : DEFAULT_LAPTOP_AC_S3_WATTS;
  }
  return state === 'S0ix' ? DEFAULT_DESKTOP_S0IX_WATTS : DEFAULT_DESKTOP_S3_WATTS;
}

export interface SleepPowerModelInput {
  enabled: boolean;
  isLaptop: boolean;
  customPcSleepWatts?: number | null;
  calibratedPcSleepWatts?: number | null;
  externalMonitorCount: number;
  externalMonitorStandbyWatts: number;
}

export interface SleepWallPower {
  pcWatts: number;
  displayWatts: number;
  totalWatts: number;
}

export function resolveSleepWallPower(
  state: SleepState,
  acOnline: boolean,
  cfg: SleepPowerModelInput
): SleepWallPower {
  if (!cfg.enabled || state === 'S4' || (cfg.isLaptop && !acOnline)) {
    return { pcWatts: 0, displayWatts: 0, totalWatts: 0 };
  }

  const [minW, maxW] = sleepPcWattBounds(cfg.isLaptop);
  let pcWatts: number;
  if (
    cfg.customPcSleepWatts != null &&
    Number.isFinite(cfg.customPcSleepWatts) &&
    cfg.customPcSleepWatts >= 0
  ) {
    pcWatts = clamp(cfg.customPcSleepWatts, minW, maxW);
  } else if (
    cfg.calibratedPcSleepWatts != null &&
    Number.isFinite(cfg.calibratedPcSleepWatts) &&
    cfg.calibratedPcSleepWatts > 0
  ) {
    pcWatts = clamp(cfg.calibratedPcSleepWatts, minW, maxW);
  } else {
    pcWatts = defaultPcSleepWatts(state, cfg.isLaptop);
  }

  const perMon = Number.isFinite(cfg.externalMonitorStandbyWatts)
    ? clamp(cfg.externalMonitorStandbyWatts, 0, MAX_EXT_MONITOR_STANDBY_WATTS)
    : DEFAULT_EXT_MONITOR_STANDBY_WATTS;
  const displayWatts = clamp(
    Math.max(0, cfg.externalMonitorCount) * perMon,
    0,
    MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS
  );

  return {
    pcWatts,
    displayWatts,
    totalWatts: pcWatts + displayWatts,
  };
}

export interface LaptopSleepEnergyInput {
  acStart: boolean;
  acEnd: boolean;
  battStartWh?: number | null;
  battEndWh?: number | null;
  standbyWallWatts: number;
  dtSec: number;
  chargerEfficiency: number;
}

export function computeLaptopSleepWallKwh(input: LaptopSleepEnergyInput): number {
  const dtSec = Number.isFinite(input.dtSec) ? Math.max(0, input.dtSec) : 0;
  const standbyW = Number.isFinite(input.standbyWallWatts)
    ? Math.max(0, input.standbyWallWatts)
    : 0;
  const eff = Number.isFinite(input.chargerEfficiency)
    ? clamp(input.chargerEfficiency, 0.7, 0.98)
    : LAPTOP_CHARGER_EFFICIENCY;
  const standbyKwh = (standbyW * dtSec) / 3_600_000;

  let rechargeKwh = 0;
  let battGainedOrEqual = true;
  if (
    input.battStartWh != null &&
    input.battEndWh != null &&
    Number.isFinite(input.battStartWh) &&
    Number.isFinite(input.battEndWh) &&
    input.battStartWh >= 0 &&
    input.battEndWh >= 0
  ) {
    rechargeKwh = Math.max(0, input.battEndWh - input.battStartWh) / (1000 * eff);
    battGainedOrEqual = input.battEndWh >= input.battStartWh;
  }

  if (!input.acStart && !input.acEnd) return 0;
  if (input.acStart && input.acEnd) return standbyKwh + rechargeKwh;
  if (!input.acStart && input.acEnd) {
    return battGainedOrEqual ? rechargeKwh + 0.5 * standbyKwh : rechargeKwh;
  }
  return 0.5 * standbyKwh;
}

export function splitSleepCategoryKwh(
  sleepKwh: number,
  displayWatts: number,
  totalWatts: number
): CategoryWatts {
  const safeKwh = Number.isFinite(sleepKwh) ? Math.max(0, sleepKwh) : 0;
  const dispRatio =
    Number.isFinite(totalWatts) && totalWatts > 0 && Number.isFinite(displayWatts)
      ? clamp(Math.max(0, displayWatts) / totalWatts, 0, 1)
      : 0;
  const display = safeKwh * dispRatio;
  const system = Math.max(0, safeKwh - display);
  return {
    compute: 0,
    display,
    peripheral: 0,
    system,
  };
}

export function activeKwhOf(totalKwh: number, sleepKwh?: number | null): number {
  const total = Number.isFinite(totalKwh) ? Math.max(0, totalKwh) : 0;
  const sleep =
    sleepKwh != null && Number.isFinite(sleepKwh) ? Math.max(0, sleepKwh) : 0;
  return Math.max(0, total - sleep);
}

export function activeAvgWatts(
  totalKwh: number,
  sleepKwh: number | null | undefined,
  activeSec: number
): number | null {
  if (!Number.isFinite(activeSec) || activeSec <= 0) return null;
  const actKwh = activeKwhOf(totalKwh, sleepKwh);
  if (actKwh <= 0) return null;
  return (actKwh * 3_600_000) / activeSec;
}

export interface HourReconcileOutput {
  deltaSleepSec: number;
  deltaSleepKwh: number;
  nextSleepSec: number;
  nextSleepKwh: number;
  deltaBfSec: number;
  nextBfSec: number;
}

export function reconcileHourBucketSleepAndActive(
  liveSec: number,
  prevBfSec: number,
  prevSleepSec: number,
  prevSleepKwh: number,
  eventOnSec: number,
  eventSleepSec: number,
  eventSleepKwh: number
): HourReconcileOutput {
  const l = clamp(liveSec, 0, 3600);
  const sPrev = clamp(prevSleepSec, 0, Math.max(0, 3600 - l));
  const sPrevKwh = Math.max(0, prevSleepKwh);
  const bPrev = clamp(prevBfSec, 0, Math.max(0, 3600 - l - sPrev));

  const evSleepSec = clamp(eventSleepSec, 0, 3600);
  const evSleepKwh = Math.max(0, eventSleepKwh);
  const evOnSec = clamp(eventOnSec, 0, 3600);

  const sCap = Math.max(0, 3600 - l);
  const sTarget = Math.min(evSleepSec, sCap);
  const rawDeltaS = Math.max(0, sTarget - sPrev);

  let deltaSleepSec = 0;
  let deltaSleepKwh = 0;
  let nextSleepSec = sPrev;
  let nextSleepKwh = sPrevKwh;
  if (rawDeltaS > 1.0 && evSleepSec > 0) {
    const desiredKwh = evSleepKwh * (sTarget / evSleepSec);
    deltaSleepSec = rawDeltaS;
    deltaSleepKwh = Math.max(0, desiredKwh - sPrevKwh);
    nextSleepSec = sPrev + deltaSleepSec;
    nextSleepKwh = sPrevKwh + deltaSleepKwh;
  }

  const bCap = Math.max(0, 3600 - l - nextSleepSec);
  const bTarget = Math.min(Math.max(0, evOnSec - l), bCap);
  const rawDeltaB = Math.max(0, bTarget - bPrev);
  const deltaBfSec = rawDeltaB > 10.0 ? rawDeltaB : 0;
  const nextBfSec = bPrev + deltaBfSec;

  return {
    deltaSleepSec,
    deltaSleepKwh,
    nextSleepSec,
    nextSleepKwh,
    deltaBfSec,
    nextBfSec,
  };
}

export interface LiveEncroachmentResult {
  nextLiveSec: number;
  nextBfSec: number;
  activeEnergyCutFrac: number;
  nextSleepSec: number;
  sleepEnergyTrimKwh: number;
  trimmedAny: boolean;
}

export function computeLiveTickEncroachment(
  prevLiveSec: number,
  prevBfSec: number,
  prevSleepSec: number,
  prevSleepKwh: number,
  dtSec: number
): LiveEncroachmentResult {
  const lPrev = clamp(prevLiveSec, 0, 3600);
  const bPrev = Math.max(0, prevBfSec);
  const sPrev = Math.max(0, prevSleepSec);
  const sPrevKwh = Math.max(0, prevSleepKwh);
  const nextLiveSec = Math.min(3600, lPrev + Math.max(0, dtSec));

  let nextBfSec = bPrev;
  let activeEnergyCutFrac = 0;
  let trimmedAny = false;

  const maxBfAllowed = Math.max(0, 3600 - nextLiveSec - sPrev);
  if (bPrev > 0 && bPrev > maxBfAllowed) {
    nextBfSec = maxBfAllowed;
    const prevActiveTotal = lPrev + bPrev;
    if (prevActiveTotal > 0) {
      const cutSec = Math.max(0, bPrev - nextBfSec);
      activeEnergyCutFrac = clamp(cutSec / prevActiveTotal, 0, 1);
    }
    trimmedAny = true;
  }

  let nextSleepSec = sPrev;
  let sleepEnergyTrimKwh = 0;
  const maxSleepAllowed = Math.max(0, 3600 - nextLiveSec);
  if (sPrev > 0 && sPrev > maxSleepAllowed) {
    nextSleepSec = maxSleepAllowed;
    const keepRatio = clamp(nextSleepSec / sPrev, 0, 1);
    sleepEnergyTrimKwh = Math.max(0, sPrevKwh * (1 - keepRatio));
    trimmedAny = true;
  }

  return {
    nextLiveSec,
    nextBfSec,
    activeEnergyCutFrac,
    nextSleepSec,
    sleepEnergyTrimKwh,
    trimmedAny,
  };
}

export interface SmartPlugSleepGapInput {
  counterKind: PlugCounterKind;
  c0Kwh: number;
  c1Kwh: number;
  sameLocalDay: boolean;
  sameLocalMonth: boolean;
  month0Kwh?: number | null;
  month1Kwh?: number | null;
  dtSec: number;
  dtPostMidnightSec: number;
  otherStripWatts: number;
  modelTotalSleepWatts: number;
  extDisplayStandbyWatts: number;
  isLaptop: boolean;
  sleepState: SleepState;
  prevCalibratedPcWatts?: number | null;
}

export interface SmartPlugSleepGapOutput {
  sleepKwh: number;
  effectiveWallWatts: number;
  usedPlugCounter: boolean;
  updatedCalibratedPcWatts: number | null;
}

export function smartPlugSleepSanityBounds(
  state: SleepState,
  isLaptop: boolean,
  extDisplayStandbyWatts: number
): [number, number] {
  const extW = clamp(extDisplayStandbyWatts, 0, MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS);
  if (state === 'S4') return [0, 0];
  let pcMin: number;
  let pcMax: number;
  if (isLaptop) {
    [pcMin, pcMax] = state === 'S0ix' ? [0.3, 12.0] : [0.2, 8.0];
  } else {
    [pcMin, pcMax] = state === 'S0ix' ? [0.5, 30.0] : [0.2, 20.0];
  }
  return [pcMin, pcMax + extW * 2.0];
}

export function reconcileSmartPlugSleepGap(
  input: SmartPlugSleepGapInput
): SmartPlugSleepGapOutput {
  const dtSec = Number.isFinite(input.dtSec) ? Math.max(0, input.dtSec) : 0;
  const prevCal = input.prevCalibratedPcWatts ?? null;
  if (dtSec <= 0 || input.sleepState === 'S4') {
    return {
      sleepKwh: 0,
      effectiveWallWatts: 0,
      usedPlugCounter: false,
      updatedCalibratedPcWatts: prevCal,
    };
  }

  const [pMin, pMax] = smartPlugSleepSanityBounds(
    input.sleepState,
    input.isLaptop,
    input.extDisplayStandbyWatts
  );
  const safeModelW = Number.isFinite(input.modelTotalSleepWatts)
    ? clamp(input.modelTotalSleepWatts, pMin, pMax)
    : pMin;
  const pOther = Number.isFinite(input.otherStripWatts)
    ? Math.max(0, input.otherStripWatts)
    : 0;

  let validDeltaKwh: number | null = null;
  if (Number.isFinite(input.c0Kwh) && Number.isFinite(input.c1Kwh)) {
    if (input.counterKind === 'lifetime') {
      if (input.c1Kwh >= input.c0Kwh && input.c0Kwh >= 0) {
        validDeltaKwh = input.c1Kwh - input.c0Kwh;
      }
    } else if (input.sameLocalDay && input.c1Kwh >= input.c0Kwh && input.c0Kwh >= 0) {
      validDeltaKwh = input.c1Kwh - input.c0Kwh;
    } else if (!input.sameLocalDay) {
      if (
        input.sameLocalMonth &&
        input.month0Kwh != null &&
        input.month1Kwh != null &&
        Number.isFinite(input.month0Kwh) &&
        Number.isFinite(input.month1Kwh) &&
        input.month1Kwh >= input.month0Kwh &&
        input.month0Kwh >= 0
      ) {
        validDeltaKwh = input.month1Kwh - input.month0Kwh;
      } else if (input.c1Kwh >= 0 && input.dtPostMidnightSec >= 60.0) {
        const postW = (input.c1Kwh * 3_600_000) / input.dtPostMidnightSec;
        validDeltaKwh = (postW * dtSec) / 3_600_000;
      }
    }
  }

  if (validDeltaKwh !== null) {
    const pNet = (validDeltaKwh * 3_600_000) / dtSec - pOther;
    if (Number.isFinite(pNet) && pNet >= pMin && pNet <= pMax) {
      const sleepKwh = (pNet * dtSec) / 3_600_000;
      let updatedCal = prevCal;
      if (dtSec >= SMART_PLUG_CALIBRATION_MIN_SEC) {
        const [pcMin, pcMax] = sleepPcWattBounds(input.isLaptop);
        const measuredPcW = clamp(
          pNet - Math.max(0, input.extDisplayStandbyWatts),
          pcMin,
          pcMax
        );
        const nextEwma =
          prevCal != null && Number.isFinite(prevCal) && prevCal > 0
            ? (1 - SMART_PLUG_CALIBRATION_ALPHA) * prevCal +
              SMART_PLUG_CALIBRATION_ALPHA * measuredPcW
            : measuredPcW;
        updatedCal = Math.round(clamp(nextEwma, pcMin, pcMax) * 100) / 100;
      }
      return {
        sleepKwh,
        effectiveWallWatts: pNet,
        usedPlugCounter: true,
        updatedCalibratedPcWatts: updatedCal,
      };
    }
  }

  return {
    sleepKwh: (safeModelW * dtSec) / 3_600_000,
    effectiveWallWatts: safeModelW,
    usedPlugCounter: false,
    updatedCalibratedPcWatts: prevCal,
  };
}
