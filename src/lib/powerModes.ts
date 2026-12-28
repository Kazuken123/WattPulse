import type {
  AppSettings,
  BudgetProgressSummary,
  BudgetSettings,
  PowerAutomationSettings,
  PowerModeId,
  SmartPlugSettings,
} from '../types/telemetry';
import { formatDurationVi } from './format';
import { DEFAULT_IDLE_AUTOMATION_POLICY } from './idlePolicy';
import {
  calculatePcElectricityCost,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
  getTiersForMode,
} from './tariff';

export interface PowerModeProfile {
  id: PowerModeId;
  name: string;
  tagline: string;
  description: string;
  accentColor: string;
  windowsPlan: 'high' | 'balanced' | 'saver';
  windowsPlanLabel: string;
  targetRefreshHz: number | 'max';
  refreshLabel: string;
  vampireThresholdW: number | null; // null = disabled
  afkMonitorOffMin: number | null; // null = disabled
  afkSleepMin: number | null;
  estSavingsWatts: [number, number];
  /** Reminder repeat interval (minutes) when user does NOT click Dismiss on a notification */
  notifyRepeatWarningMin: number;
  notifyRepeatCriticalMin: number;
}

export const POWER_MODES: PowerModeProfile[] = [
  {
    id: 'freedom',
    name: 'Tự do',
    tagline: 'Hiệu năng tối đa · Không giới hạn',
    description: 'Mở hết công suất CPU/GPU và tần số quét cao nhất màn hình, không tự can thiệp app chạy nền. Nhắc lại cảnh báo mỗi 30p nếu chưa Dismiss.',
    accentColor: '#FF9F0A',
    windowsPlan: 'high',
    windowsPlanLabel: 'High Performance',
    targetRefreshHz: 'max',
    refreshLabel: 'Tối đa (Max Hz)',
    vampireThresholdW: null,
    afkMonitorOffMin: null,
    afkSleepMin: null,
    estSavingsWatts: [0, 0],
    notifyRepeatWarningMin: 30,
    notifyRepeatCriticalMin: 30,
  },
  {
    id: 'balanced',
    name: 'Cân bằng',
    tagline: 'Mượt mà · Tự nâng Max Hz khi chơi/render',
    description: 'Dùng Windows Balanced, hạ nhẹ tần số quét khi làm việc thường và tự trả Max Hz khi chơi game, render hay xem video; giảm tải app nền >18W.',
    accentColor: '#0A84FF',
    windowsPlan: 'balanced',
    windowsPlanLabel: 'Balanced',
    targetRefreshHz: 120,
    refreshLabel: 'Mượt (tự nâng Max)',
    vampireThresholdW: 18,
    afkMonitorOffMin: 15,
    afkSleepMin: null,
    estSavingsWatts: [18, 34],
    notifyRepeatWarningMin: 30,
    notifyRepeatCriticalMin: 30,
  },
  {
    id: 'eco',
    name: 'Tiết kiệm',
    tagline: 'Cắt 30–40% điện · Khuyên dùng hằng ngày',
    description: 'Bật Windows Power Saver, hạ màn hình về mức thấp nhất mượt (60Hz), chặn app nền >12W, tắt màn sau 5p AFK · nhắc lại mỗi 20p (15p khi 100%).',
    accentColor: '#30D158',
    windowsPlan: 'saver',
    windowsPlanLabel: 'Power Saver',
    targetRefreshHz: 60,
    refreshLabel: '60 Hz tiết kiệm',
    vampireThresholdW: 12,
    afkMonitorOffMin: 5,
    afkSleepMin: null,
    estSavingsWatts: [38, 68],
    notifyRepeatWarningMin: 20,
    notifyRepeatCriticalMin: 15,
  },
  {
    id: 'ultra',
    name: 'Siêu tiết kiệm',
    tagline: 'Giảm tối đa chi phí · Treo máy / Làm nhẹ',
    description: 'Power Saver + 60Hz, tự đóng băng 0W app nền ngốn >8W, tắt màn sau 3p AFK, tùy chọn Sleep 20p · nhắc lại nghiêm ngặt mỗi 15p (10p khi vượt trần).',
    accentColor: '#38BDF8',
    windowsPlan: 'saver',
    windowsPlanLabel: 'Power Saver',
    targetRefreshHz: 60,
    refreshLabel: '60 Hz tối giản',
    vampireThresholdW: 8,
    afkMonitorOffMin: 3,
    afkSleepMin: 20,
    estSavingsWatts: [55, 95],
    notifyRepeatWarningMin: 15,
    notifyRepeatCriticalMin: 10,
  },
];

export const DEFAULT_PROTECTED_APPS: string[] = [
  'windows-system',
  'windows-defender',
  'wattpulse',
  'explorer',
  'nvidia',
  'antigravity',
  'vscode',
  'chrome',
  'msedge',
  'firefox',
  'opera',
  'discord',
  'zalo',
];

export const DEFAULT_POWER_AUTOMATION: PowerAutomationSettings = {
  activeMode: 'balanced',
  allowRefreshRateSwitch: true,
  autoGameBoost: true,
  autoBoostRender: true,
  autoBoostVideo: true,
  customBoostAppKeys: [],
  autoSaverEnabled: true,
  autoSaverAction: 'eco',
  autoMonitorOffEnabled: true,
  autoSleepInUltra: false,
  protectedAppKeys: [...DEFAULT_PROTECTED_APPS],
  idlePolicy: {
    ...DEFAULT_IDLE_AUTOMATION_POLICY,
    keepAwakeApps: [],
    schedules: [],
    appOverrides: [],
    unsavedWorkAppKeys: [],
    profiles: {
      default: { ...DEFAULT_IDLE_AUTOMATION_POLICY.profiles.default },
      game: { ...DEFAULT_IDLE_AUTOMATION_POLICY.profiles.game },
      render: { ...DEFAULT_IDLE_AUTOMATION_POLICY.profiles.render },
      ai: { ...DEFAULT_IDLE_AUTOMATION_POLICY.profiles.ai },
    },
  },
};

export const DEFAULT_SMART_PLUG_SETTINGS: SmartPlugSettings = {
  enabled: false,
  provider: 'shelly',
  host: '',
  port: 80,
  username: '',
  password: '',
  jsonPowerPath: 'apower',
  pollIntervalSec: 2,
};

/**
 * Resolves the exact target refresh rate for ANY monitor (60/75/100/120/144/165/180/240/360 Hz)
 * without ever hardcoding a single user's monitor spec.
 */
export function resolveModeTargetHz(mode: PowerModeId, supportedRates?: number[]): number {
  const clean = Array.from(
    new Set((supportedRates ?? []).filter((r) => Number.isFinite(r) && r >= 48).map((r) => Math.round(r)))
  ).sort((a, b) => a - b);

  if (clean.length === 0) {
    return mode === 'eco' || mode === 'ultra' ? 60 : mode === 'balanced' ? 120 : 60;
  }

  const maxHz = clean[clean.length - 1];
  const minSafeHz = clean.find((r) => r >= 59) ?? clean[0];

  if (mode === 'freedom') return maxHz;
  if (mode === 'eco' || mode === 'ultra') return minSafeHz;

  // Balanced mode: keep smooth step below maxHz (closest to 120Hz in [90..125]), or keep maxHz on <=75Hz panels
  if (maxHz <= 75) return maxHz;
  const midBand = clean.filter((r) => r >= 90 && r <= 125 && r < maxHz);
  if (midBand.length > 0) {
    return midBand.reduce((best, cur) =>
      Math.abs(cur - 120) < Math.abs(best - 120) ? cur : best
    );
  }
  const belowMax = clean.filter((r) => r >= 75 && r < maxHz);
  if (belowMax.length > 0) return belowMax[belowMax.length - 1];
  return minSafeHz;
}

/**
 * Realistic load-dependent 80 Plus PSU efficiency curve.
 * PSUs peak around 45-55% rated load and dip slightly below 15% load.
 */
export function computePsuEfficiencyAtLoad(
  ratedEfficiency: number,
  dcWatts: number,
  psuRatedWatts = 650
): number {
  const peak = Math.max(0.75, Math.min(0.96, ratedEfficiency || 0.9));
  const rated = Math.max(250, Math.min(2000, psuRatedWatts || 650));
  const loadRatio = Math.max(0.02, Math.min(1.1, Math.max(0, dcWatts) / rated));

  let delta = 0;
  if (loadRatio < 0.1) {
    // Low-load dip: -6% at 2% load ramping smoothly to -2.5% at 10% load
    delta = -0.06 + ((loadRatio - 0.02) / 0.08) * 0.035;
  } else if (loadRatio < 0.2) {
    delta = -0.025 + ((loadRatio - 0.1) / 0.1) * 0.015;
  } else if (loadRatio <= 0.6) {
    delta = -0.01 + Math.sin(((loadRatio - 0.2) / 0.4) * Math.PI) * 0.01;
  } else {
    delta = -((loadRatio - 0.6) / 0.4) * 0.025;
  }
  return Math.max(0.72, Math.min(0.96, peak + delta));
}

export const DEFAULT_BUDGET_SETTINGS: BudgetSettings = {
  enabled: true,
  monthlyGoalType: 'vnd',
  monthlyGoalVnd: 150000,
  monthlyGoalKwh: 60,
  dailyCapStrategy: 'adaptive',
  dailyTimeCapEnabled: true,
  dailyTimeCapHours: 8,
  autoEcoOnDailyCap: false,
  notifyEnabled: true,
  notifyDaily80: true,
  notifyDaily100: true,
  notifyTimeCap: true,
  notifyMonthlyAndTier: true,
  notifyWasteVampire: true,
  dismissedAlertIds: [],
};

export function getPowerModeProfile(id: PowerModeId): PowerModeProfile {
  return POWER_MODES.find((m) => m.id === id) ?? POWER_MODES[1];
}

export function getAlertReminderIntervalMin(
  mode: PowerModeId,
  severity: 'warning' | 'critical'
): number {
  const p = getPowerModeProfile(mode);
  return severity === 'critical' ? p.notifyRepeatCriticalMin : p.notifyRepeatWarningMin;
}

export function isAppProtected(appKey: string, protectedList: string[]): boolean {
  const low = (appKey || '').toLowerCase();
  if (
    low === 'windows-system' ||
    low === 'windows-defender' ||
    low === 'wattpulse' ||
    low === 'explorer' ||
    low === 'nvidia'
  ) {
    return true;
  }
  return protectedList.some((p) => p.toLowerCase() === low);
}

/**
 * Exact closed-form inverse solving PC monthly kWh for a desired monthly VND budget
 * under EVN progressive or fixed tariff (Z3-proved exact for all targetVnd >= 0).
 */
export function solveMonthlyKwhForVndBudget(targetVnd: number, settings: AppSettings): number {
  const goal = Math.max(0, Number.isFinite(targetVnd) ? targetVnd : 0);
  if (goal <= 0) return 0;
  if (settings.tariffMode === 'fixed') {
    const vatMult =
      settings.enterprise?.appMode === 'enterprise_employee'
        ? 1 + Math.max(0, settings.vatPercent) / 100
        : 1;
    const r = Math.max(1, settings.fixedRateVnd * vatMult);
    return goal / r;
  }

  const tiers = getTiersForMode(settings.tariffMode);
  const start = Math.max(0, settings.householdBaselineKwh);
  const vatMult = 1 + Math.max(0, settings.vatPercent) / 100;
  let remPreVat = goal / vatMult;
  let kwh = 0;
  let prev = 0;

  for (const tier of tiers) {
    if (remPreVat <= 0) break;
    if (tier.upToKwh === null) {
      kwh += remPreVat / tier.priceVnd;
      remPreVat = 0;
    } else {
      const capKwh = Math.max(0, tier.upToKwh - Math.max(start, prev));
      const maxTierPreVat = capKwh * tier.priceVnd;
      const takePreVat = Math.min(remPreVat, maxTierPreVat);
      kwh += takePreVat / tier.priceVnd;
      remPreVat -= takePreVat;
      prev = tier.upToKwh;
    }
  }
  return kwh;
}

/**
 * Computes exact daily & monthly cost/kWh/time caps and next EVN tier distance,
 * honoring exact calendar days (28/29/30/31) and adaptive remaining-day balancing.
 */
export function computeBudgetProgress(params: {
  monthSpentKwh: number;
  monthSpentVnd: number;
  todaySpentKwh: number;
  todaySpentVnd: number;
  todayActiveSec: number;
  settings: AppSettings;
  now?: Date;
}): BudgetProgressSummary {
  const {
    monthSpentKwh,
    monthSpentVnd,
    todaySpentKwh,
    todaySpentVnd,
    todayActiveSec,
    settings,
    now = new Date(),
  } = params;

  const budget = settings.budget ?? DEFAULT_BUDGET_SETTINGS;
  const cycle = getCurrentBillingCycle(now, settings.billingStartDay);

  let monthlyGoalVnd: number;
  let monthlyGoalKwh: number;
  if (budget.monthlyGoalType === 'kwh') {
    monthlyGoalKwh = Math.max(1, budget.monthlyGoalKwh || 60);
    monthlyGoalVnd = calculatePcElectricityCost(monthlyGoalKwh, settings).totalVnd;
  } else {
    monthlyGoalVnd = Math.max(1000, budget.monthlyGoalVnd || 150000);
    monthlyGoalKwh = solveMonthlyKwhForVndBudget(monthlyGoalVnd, settings);
  }

  const remainingDaysIncludingToday = Math.max(1, cycle.daysInCycle - cycle.daysElapsed + 1);
  const spentBeforeTodayVnd = Math.max(0, monthSpentVnd - todaySpentVnd);
  const spentBeforeTodayKwh = Math.max(0, monthSpentKwh - todaySpentKwh);

  let dailyCapVnd: number;
  let dailyCapKwh: number;
  if (budget.dailyCapStrategy === 'adaptive') {
    dailyCapVnd = Math.max(0, monthlyGoalVnd - spentBeforeTodayVnd) / remainingDaysIncludingToday;
    dailyCapKwh = Math.max(0, monthlyGoalKwh - spentBeforeTodayKwh) / remainingDaysIncludingToday;
  } else {
    dailyCapVnd = monthlyGoalVnd / cycle.daysInCycle;
    dailyCapKwh = monthlyGoalKwh / cycle.daysInCycle;
  }

  let monthPct: number;
  let todayPct: number;
  if (budget.monthlyGoalType === 'kwh') {
    monthPct = monthlyGoalKwh > 0 ? (monthSpentKwh / monthlyGoalKwh) * 100 : 0;
    todayPct =
      dailyCapKwh > 0.001 ? (todaySpentKwh / dailyCapKwh) * 100 : todaySpentKwh > 0 ? 100 : 0;
  } else {
    monthPct = monthlyGoalVnd > 0 ? (monthSpentVnd / monthlyGoalVnd) * 100 : 0;
    todayPct =
      dailyCapVnd > 1 ? (todaySpentVnd / dailyCapVnd) * 100 : todaySpentVnd > 0 ? 100 : 0;
  }

  const dailyTimeCapSec = Math.max(0.5, budget.dailyTimeCapHours || 8) * 3600;
  const todayTimePct = budget.dailyTimeCapEnabled ? (todayActiveSec / dailyTimeCapSec) * 100 : 0;

  // Next EVN tier distance check
  let nextTierLabel: string | null = null;
  let kwhToNextTier: number | null = null;
  let nextTierRateVnd: number | null = null;

  if (settings.tariffMode !== 'fixed') {
    const tiers = getTiersForMode(settings.tariffMode);
    const totalPos = Math.max(0, settings.householdBaselineKwh) + Math.max(0, monthSpentKwh);
    const vatMult = 1 + Math.max(0, settings.vatPercent) / 100;
    const idx = tiers.findIndex((t) => t.upToKwh === null || totalPos < t.upToKwh);
    if (idx >= 0 && tiers[idx].upToKwh !== null && idx + 1 < tiers.length) {
      nextTierLabel = tiers[idx + 1].label;
      kwhToNextTier = Math.max(0, tiers[idx].upToKwh! - totalPos);
      nextTierRateVnd = tiers[idx + 1].priceVnd * vatMult;
    }
  }

  const maxPct = Math.max(todayPct, monthPct, budget.dailyTimeCapEnabled ? todayTimePct : 0);
  const status: 'safe' | 'warning' | 'exceeded' =
    maxPct >= 100 ? 'exceeded' : maxPct >= 80 ? 'warning' : 'safe';

  return {
    enabled: budget.enabled,
    monthlyGoalVnd,
    monthlyGoalKwh,
    monthSpentVnd,
    monthSpentKwh,
    monthPct,
    dailyCapVnd,
    dailyCapKwh,
    todaySpentVnd,
    todaySpentKwh,
    todayPct,
    dailyTimeCapSec,
    todayActiveSec,
    todayTimePct,
    status,
    nextTierLabel,
    kwhToNextTier,
    nextTierRateVnd,
  };
}

export interface TodayBudgetCardState {
  energyStatus: 'safe' | 'warning' | 'exceeded';
  badgeLabel: string | null;
  badgeTone: 'safe' | 'warning' | 'danger';
  secondaryNote: string | null;
}

function formatCapHoursCompact(sec: number): string {
  const hours = sec / 3600;
  return `${Number.isInteger(hours) ? hours : Number(hours.toFixed(1)).toLocaleString('vi-VN')}g`;
}

/**
 * Separates the visual state of today's electricity meter (`todayPct`) from
 * secondary caps (daily active-time cap or monthly cap) so a safe 17% electricity
 * bar is never mislabeled or painted red as "Đã vượt" when only daily hours exceeded.
 */
export function resolveTodayBudgetCardState(
  budget: BudgetProgressSummary,
  dailyTimeCapEnabled: boolean
): TodayBudgetCardState {
  const energyStatus: 'safe' | 'warning' | 'exceeded' =
    budget.todayPct >= 100 ? 'exceeded' : budget.todayPct >= 80 ? 'warning' : 'safe';
  const timeExceeded = dailyTimeCapEnabled && budget.todayTimePct >= 100;
  const timeWarning = dailyTimeCapEnabled && budget.todayTimePct >= 80 && budget.todayTimePct < 100;
  const monthExceeded = budget.monthPct >= 100;
  const timeNote =
    timeExceeded || timeWarning
      ? `Giờ bật máy: ${formatDurationVi(budget.todayActiveSec)} / ${formatCapHoursCompact(budget.dailyTimeCapSec)}`
      : null;

  if (energyStatus === 'exceeded') {
    return {
      energyStatus,
      badgeLabel: 'Đã vượt',
      badgeTone: 'danger',
      secondaryNote: timeExceeded ? timeNote : null,
    };
  }
  if (energyStatus === 'warning') {
    return {
      energyStatus,
      badgeLabel: timeExceeded ? 'Vượt giờ dùng' : 'Sắp hết',
      badgeTone: timeExceeded ? 'danger' : 'warning',
      secondaryNote: timeExceeded ? timeNote : null,
    };
  }
  if (timeExceeded) {
    return {
      energyStatus: 'safe',
      badgeLabel: 'Vượt giờ dùng',
      badgeTone: 'danger',
      secondaryNote: timeNote,
    };
  }
  if (monthExceeded) {
    return {
      energyStatus: 'safe',
      badgeLabel: 'Vượt kỳ này',
      badgeTone: 'danger',
      secondaryNote: `Tổng kỳ đạt ${Math.round(budget.monthPct)}% hạn mức`,
    };
  }
  if (timeWarning) {
    return {
      energyStatus: 'safe',
      badgeLabel: 'Sắp hết giờ',
      badgeTone: 'warning',
      secondaryNote: timeNote,
    };
  }
  return {
    energyStatus: 'safe',
    badgeLabel: null,
    badgeTone: 'safe',
    secondaryNote: null,
  };
}

export function estimateMonthlyVndForWatts(
  watts: number,
  dailyHours: number,
  monthKwhSoFar: number,
  settings: AppSettings,
  daysInMonth = 30
): number {
  const rate = getMarginalRateVndPerKwh(monthKwhSoFar, settings);
  return ((Math.max(0, watts) * Math.max(1, dailyHours) * daysInMonth) / 1000) * rate;
}
