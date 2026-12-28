import type {
  AppSettings,
  CategoryWatts,
  ComponentCategory,
  DayRecord,
  HardwareComponent,
  HistoryPayload,
  LiveSnapshot,
} from '../types/telemetry';
import {
  calculatePcElectricityCost,
  getCurrentBillingCycle,
  getMarginalRateVndPerKwh,
  kwhToVnd,
} from './tariff';
import { allocateLargestRemainder, formatLocalDateKey } from './format';

export type HardwarePeriodScope = 'today' | 'month';

export interface HardwareSystemItemEstimate {
  id: string;
  name: string;
  liveWatts: number;
  estKwh: number;
  estCostVnd: number;
  isExactSleep?: boolean;
}

export interface HardwareCategoryBreakdownRow {
  category: ComponentCategory;
  label: string;
  kwh: number;
  costVnd: number;
  displayCostVnd: number;
  sharePct: number;
  displaySharePct: number;
  liveWatts: number;
  sourceKind: 'sensor' | 'usb-spec' | 'custom' | 'estimated' | 'mixed';
  sourceLabel: string;
}

export interface HardwarePeriodBreakdown {
  scope: HardwarePeriodScope;
  periodLabel: string;
  totalKwh: number;
  totalCostVnd: number;
  effectiveRateVndPerKwh: number;
  activeSec: number;
  sleepSec: number;
  sleepKwh: number;
  sleepCostVnd: number;
  rows: HardwareCategoryBreakdownRow[];
  computeTotalKwh: number;
  computeTotalVnd: number;
  appsDynamicKwh: number;
  appsDynamicVnd: number;
  computeStaticIdleKwh: number;
  computeStaticIdleVnd: number;
  systemBreakdown: HardwareSystemItemEstimate[];
  meteredBySmartPlug: boolean;
  measuredLiveWatts: number;
  estimatedLiveWatts: number;
  measuredSharePct: number;
}

function sumCategoryWatts(c: CategoryWatts | undefined): number {
  if (!c) return 0;
  return (
    Math.max(0, c.compute) +
    Math.max(0, c.display) +
    Math.max(0, c.peripheral) +
    Math.max(0, c.system)
  );
}

function resolveCategorySource(
  category: ComponentCategory,
  components: HardwareComponent[],
  meteredBySmartPlug: boolean
): { sourceKind: HardwareCategoryBreakdownRow['sourceKind']; sourceLabel: string } {
  if (meteredBySmartPlug) {
    return { sourceKind: 'sensor', sourceLabel: 'Ổ cắm LAN' };
  }
  const active = components.filter((c) => c.category === category && c.enabled !== false);
  if (active.length === 0) {
    return { sourceKind: 'estimated', sourceLabel: 'Ước tính' };
  }
  const sources = new Set(active.map((c) => c.source));
  if (sources.size === 1) {
    const only = active[0].source;
    if (only === 'sensor') return { sourceKind: 'sensor', sourceLabel: 'Cảm biến thực' };
    if (only === 'usb-spec') return { sourceKind: 'usb-spec', sourceLabel: 'Thông số USB' };
    if (only === 'custom') return { sourceKind: 'custom', sourceLabel: 'Tùy chỉnh' };
    return { sourceKind: 'estimated', sourceLabel: 'Ước tính' };
  }
  if (sources.has('sensor')) return { sourceKind: 'mixed', sourceLabel: 'Cảm biến + ước tính' };
  if (sources.has('custom')) return { sourceKind: 'custom', sourceLabel: 'Có tùy chỉnh' };
  if (sources.has('usb-spec')) return { sourceKind: 'usb-spec', sourceLabel: 'Thông số USB' };
  return { sourceKind: 'estimated', sourceLabel: 'Ước tính' };
}

/**
 * Computes exact integrated energy (kWh) and VND breakdown across the 4 hardware categories
 * (`compute`, `display`, `peripheral`, `system`) for Today or Current Billing Cycle,
 * matching Overview and AppsView totals identically:
 *  - `sum(rows.kwh) === totalKwh`
 *  - `sum(rows.displayCostVnd) === Math.round(totalCostVnd)` (when totalCostVnd >= 10)
 *  - `appsDynamicKwh + computeStaticIdleKwh === computeTotalKwh`
 *  - `sum(systemBreakdown.estKwh) === systemKwh`
 */
export function computeHardwarePeriodBreakdown(params: {
  history?: HistoryPayload | null;
  snapshot: LiveSnapshot | null;
  settings: AppSettings;
  scope: HardwarePeriodScope;
  now?: Date;
}): HardwarePeriodBreakdown {
  const { history, snapshot, settings, scope, now = new Date() } = params;
  const todayKey = formatLocalDateKey(now);
  const billingCycle = getCurrentBillingCycle(now, settings.billingStartDay);
  const days: DayRecord[] = history?.days ?? [];

  const cycleDays = days.filter(
    (d) => d.date >= billingCycle.startDateKey && d.date <= billingCycle.endDateKey
  );
  const histMonthKwh = cycleDays.reduce((acc, d) => acc + Math.max(0, d.kwh), 0);
  const monthKwhTotal = Math.max(histMonthKwh, snapshot?.monthKwh ?? 0);
  const effectiveRate =
    monthKwhTotal > 0.01
      ? calculatePcElectricityCost(monthKwhTotal, settings).effectiveRateVndPerKwh
      : getMarginalRateVndPerKwh(monthKwhTotal, settings);

  const todayRec = days.find((d) => d.date === todayKey) ?? null;
  const liveExtraTodayKwh = Math.max(
    0,
    (snapshot?.todayKwh ?? 0) - Math.max(0, todayRec?.kwh ?? 0)
  );
  const snapCatSum = sumCategoryWatts(snapshot?.categoryWatts);
  const liveShare = (cat: ComponentCategory): number => {
    if (!snapshot || snapCatSum <= 0.1) return cat === 'compute' ? 0.35 : cat === 'display' ? 0.3 : cat === 'peripheral' ? 0.05 : 0.3;
    return Math.max(0, snapshot.categoryWatts[cat]) / snapCatSum;
  };

  let catKwh: CategoryWatts = { compute: 0, display: 0, peripheral: 0, system: 0 };
  let totalKwh = 0;
  let activeSec = 0;
  let sleepSec = 0;
  let sleepKwh = 0;
  let rawAppsKwh = 0;

  if (scope === 'today') {
    const baseCat = todayRec?.categoryKwh ?? { compute: 0, display: 0, peripheral: 0, system: 0 };
    catKwh = {
      compute: Math.max(0, baseCat.compute) + liveExtraTodayKwh * liveShare('compute'),
      display: Math.max(0, baseCat.display) + liveExtraTodayKwh * liveShare('display'),
      peripheral: Math.max(0, baseCat.peripheral) + liveExtraTodayKwh * liveShare('peripheral'),
      system: Math.max(0, baseCat.system) + liveExtraTodayKwh * liveShare('system'),
    };
    totalKwh = Math.max(todayRec?.kwh ?? 0, snapshot?.todayKwh ?? 0, 0);
    activeSec = Math.max(todayRec?.activeSec ?? 0, snapshot?.todayActiveSec ?? 0, 0);
    sleepSec = Math.max(todayRec?.sleepSec ?? 0, snapshot?.todaySleepSec ?? 0, 0);
    sleepKwh = Math.max(todayRec?.sleepKwh ?? 0, snapshot?.todaySleepKwh ?? 0, 0);
    rawAppsKwh = Object.values(todayRec?.apps ?? {}).reduce(
      (sum, a) => sum + Math.max(0, a.kwh),
      0
    );
  } else {
    for (const d of cycleDays) {
      catKwh.compute += Math.max(0, d.categoryKwh.compute);
      catKwh.display += Math.max(0, d.categoryKwh.display);
      catKwh.peripheral += Math.max(0, d.categoryKwh.peripheral);
      catKwh.system += Math.max(0, d.categoryKwh.system);
      activeSec += Math.max(0, d.activeSec);
      sleepSec += Math.max(0, d.sleepSec ?? 0);
      sleepKwh += Math.max(0, d.sleepKwh ?? 0);
      rawAppsKwh += Object.values(d.apps ?? {}).reduce((sum, a) => sum + Math.max(0, a.kwh), 0);
    }
    const extraMonthKwh = Math.max(0, monthKwhTotal - histMonthKwh);
    if (extraMonthKwh > 0) {
      catKwh.compute += extraMonthKwh * liveShare('compute');
      catKwh.display += extraMonthKwh * liveShare('display');
      catKwh.peripheral += extraMonthKwh * liveShare('peripheral');
      catKwh.system += extraMonthKwh * liveShare('system');
    }
    totalKwh = monthKwhTotal;
    activeSec = Math.max(activeSec, snapshot?.monthActiveSec ?? 0);
    sleepSec = Math.max(sleepSec, snapshot?.monthSleepSec ?? 0);
    sleepKwh = Math.max(sleepKwh, snapshot?.monthSleepKwh ?? 0);
  }

  // Normalize categoryKwh to strictly sum to totalKwh (protects against tiny float drift)
  const catSumKwh = sumCategoryWatts(catKwh);
  if (catSumKwh > 1e-9 && totalKwh > 1e-9 && Math.abs(catSumKwh - totalKwh) > 1e-9) {
    const k = totalKwh / catSumKwh;
    catKwh = {
      compute: catKwh.compute * k,
      display: catKwh.display * k,
      peripheral: catKwh.peripheral * k,
      system: catKwh.system * k,
    };
  } else if (catSumKwh > totalKwh) {
    totalKwh = catSumKwh;
  }

  const totalCostVnd =
    scope === 'month'
      ? calculatePcElectricityCost(totalKwh, settings).totalVnd
      : kwhToVnd(totalKwh, effectiveRate);

  const plug = snapshot?.smartPlug;
  const meteredBySmartPlug = Boolean(
    plug?.enabled && plug.connected && plug.wallWatts != null && plug.wallWatts > 5
  );
  const components = snapshot?.components ?? [];

  const orderedCats: Array<{ category: ComponentCategory; label: string }> = [
    { category: 'compute', label: 'CPU và GPU' },
    { category: 'display', label: 'Màn hình' },
    { category: 'peripheral', label: 'Ngoại vi' },
    { category: 'system', label: 'Hệ thống và PSU' },
  ];

  const rawCosts = orderedCats.map(({ category }) => kwhToVnd(catKwh[category], effectiveRate));
  const rawPcts = orderedCats.map(({ category }) =>
    totalKwh > 1e-9 ? (catKwh[category] / totalKwh) * 100 : 0
  );
  const allocCosts =
    totalCostVnd >= 10
      ? allocateLargestRemainder(rawCosts, Math.round(totalCostVnd))
      : rawCosts;
  const allocPcts =
    totalKwh > 1e-9 ? allocateLargestRemainder(rawPcts, 100) : [0, 0, 0, 0];

  const rows: HardwareCategoryBreakdownRow[] = orderedCats.map(({ category, label }, idx) => {
    const src = resolveCategorySource(category, components, meteredBySmartPlug);
    return {
      category,
      label,
      kwh: catKwh[category],
      costVnd: rawCosts[idx],
      displayCostVnd: allocCosts[idx],
      sharePct: rawPcts[idx],
      displaySharePct: allocPcts[idx],
      liveWatts: snapshot?.categoryWatts[category] ?? 0,
      sourceKind: src.sourceKind,
      sourceLabel: src.sourceLabel,
    };
  });

  // Compute sub-breakdown: dynamic attributed apps + static silicon idle/unattributed
  const computeTotalKwh = catKwh.compute;
  const computeTotalVnd = allocCosts[0];
  const appsDynamicKwh = Math.min(computeTotalKwh, Math.max(0, rawAppsKwh));
  const computeStaticIdleKwh = Math.max(0, computeTotalKwh - appsDynamicKwh);
  const [appsDynamicVnd, computeStaticIdleVnd] =
    computeTotalVnd >= 10
      ? allocateLargestRemainder(
          [kwhToVnd(appsDynamicKwh, effectiveRate), kwhToVnd(computeStaticIdleKwh, effectiveRate)],
          Math.round(computeTotalVnd)
        )
      : [kwhToVnd(appsDynamicKwh, effectiveRate), kwhToVnd(computeStaticIdleKwh, effectiveRate)];

  // System sub-breakdown: exact sleep standby share + proportional live shares of Motherboard / PSU / RAM / Cooling / SSD
  const systemKwh = catKwh.system;
  const systemVnd = allocCosts[3];
  const sleepDisplayShare =
    sleepKwh > 0 && catKwh.display > 0 ? Math.min(sleepKwh * 0.125, catKwh.display) : 0;
  const sleepSystemKwh = Math.min(systemKwh, Math.max(0, sleepKwh - sleepDisplayShare));
  const systemActiveKwh = Math.max(0, systemKwh - sleepSystemKwh);

  const sysComps = components
    .filter((c) => c.category === 'system' && c.enabled !== false && c.watts > 0.05)
    .sort((a, b) => b.watts - a.watts);
  const sysLiveSum = sysComps.reduce((s, c) => s + c.watts, 0);

  const rawSysItems: Array<{
    id: string;
    name: string;
    liveWatts: number;
    estKwh: number;
    isExactSleep?: boolean;
  }> = [];

  if (sysLiveSum > 0.05 && systemActiveKwh > 1e-6) {
    for (const c of sysComps) {
      const share = c.watts / sysLiveSum;
      rawSysItems.push({
        id: c.id,
        name: c.id === 'psu-loss' ? 'Hao hụt bộ nguồn (PSU)' : c.name,
        liveWatts: c.watts,
        estKwh: systemActiveKwh * share,
      });
    }
  }
  if (sleepSystemKwh > 0.00005) {
    rawSysItems.push({
      id: 'sleep-standby',
      name: 'Chế độ ngủ (Standby PC)',
      liveWatts: sleepSec > 0 ? (sleepSystemKwh * 3_600_000) / sleepSec : 0,
      estKwh: sleepSystemKwh,
      isExactSleep: true,
    });
  }
  const sysItemCosts =
    rawSysItems.length > 0 && systemVnd >= 10
      ? allocateLargestRemainder(
          rawSysItems.map((it) => kwhToVnd(it.estKwh, effectiveRate)),
          Math.round(systemVnd)
        )
      : rawSysItems.map((it) => kwhToVnd(it.estKwh, effectiveRate));

  const systemBreakdown: HardwareSystemItemEstimate[] = rawSysItems.map((it, i) => ({
    ...it,
    estCostVnd: sysItemCosts[i] ?? 0,
  }));

  // Live sensor-measured vs model-estimated split (honors measured vs estimated transparency)
  let measuredLiveWatts = 0;
  let estimatedLiveWatts = 0;
  if (meteredBySmartPlug && snapshot) {
    measuredLiveWatts = snapshot.wallWatts;
    estimatedLiveWatts = 0;
  } else if (snapshot) {
    for (const c of components) {
      if (c.enabled === false || !Number.isFinite(c.watts) || c.watts <= 0) continue;
      if (c.category === 'peripheral' && !c.connectionType.includes('USB') && c.source !== 'custom') {
        continue;
      }
      if (c.source === 'sensor') {
        measuredLiveWatts += c.watts;
      } else {
        estimatedLiveWatts += c.watts;
      }
    }
  }
  const liveSplitTotal = measuredLiveWatts + estimatedLiveWatts;
  const measuredSharePct =
    liveSplitTotal > 0.1
      ? Math.min(100, Math.max(0, (measuredLiveWatts / liveSplitTotal) * 100))
      : 0;

  return {
    scope,
    periodLabel: scope === 'today' ? 'Hôm nay' : billingCycle.fullLabel,
    totalKwh,
    totalCostVnd,
    effectiveRateVndPerKwh: effectiveRate,
    activeSec,
    sleepSec,
    sleepKwh,
    sleepCostVnd: kwhToVnd(sleepKwh, effectiveRate),
    rows,
    computeTotalKwh,
    computeTotalVnd,
    appsDynamicKwh,
    appsDynamicVnd,
    computeStaticIdleKwh,
    computeStaticIdleVnd,
    systemBreakdown,
    meteredBySmartPlug,
    measuredLiveWatts,
    estimatedLiveWatts,
    measuredSharePct,
  };
}
