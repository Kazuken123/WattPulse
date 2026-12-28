import type { OrganizationPolicy } from './types.js';

const EVN_5_TIER = [
  { limit: 100, rate: 1901 },
  { limit: 200, rate: 2289 },
  { limit: 400, rate: 2894 },
  { limit: 700, rate: 3456 },
  { limit: Infinity, rate: 3844 },
];

const EVN_6_TIER = [
  { limit: 50, rate: 1984 },
  { limit: 100, rate: 2050 },
  { limit: 200, rate: 2380 },
  { limit: 300, rate: 2998 },
  { limit: 400, rate: 3350 },
  { limit: Infinity, rate: 3460 },
];

function calcTieredSubtotal(kwh: number, tiers: Array<{ limit: number; rate: number }>): number {
  let remaining = Math.max(0, kwh);
  let prev = 0;
  let sum = 0;
  for (const tier of tiers) {
    if (remaining <= 0) break;
    const width = tier.limit === Infinity ? remaining : Math.max(0, tier.limit - prev);
    const used = Math.min(remaining, width);
    sum += used * tier.rate;
    remaining -= used;
    prev = tier.limit;
  }
  return sum;
}

/**
 * Authoritative server-side electricity cost calculation.
 * Never trusts client-submitted currency totals; always uses organization policy.
 */
export function computeCompanyCostVnd(kwh: number, policy: OrganizationPolicy): number {
  const safeKwh = Number.isFinite(kwh) && kwh > 0 ? kwh : 0;
  const vatMult = 1 + Math.max(0, Math.min(30, policy.vatPercent)) / 100;
  let subtotal: number;

  if (policy.tariffMode === 'evn-5-tier') {
    subtotal = calcTieredSubtotal(safeKwh, EVN_5_TIER);
  } else if (policy.tariffMode === 'evn-6-tier') {
    subtotal = calcTieredSubtotal(safeKwh, EVN_6_TIER);
  } else {
    subtotal = safeKwh * Math.max(500, policy.fixedRateVnd);
  }

  return Math.round(subtotal * vatMult);
}
