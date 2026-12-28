export function formatWatts(w: number, decimals = 1): string {
  if (!Number.isFinite(w)) return '0 W';
  const rounded = Number(w.toFixed(decimals));
  if (Math.abs(rounded) >= 1000) {
    const kw = w / 1000;
    const kwDecimals = Math.abs(kw) >= 100 ? 1 : 2;
    const trimmed = kw
      .toFixed(kwDecimals)
      .replace(/\.?0+$/, '');
    return `${trimmed.replace('.', ',')} kW`;
  }
  return `${w.toFixed(decimals).replace('.', ',')} W`;
}

export function formatKwh(kwh: number, compact = false): string {
  if (!Number.isFinite(kwh) || kwh <= 0) return compact ? '0 Wh' : '0,000 kWh';
  if (compact && kwh < 0.1) {
    return `${(kwh * 1000).toFixed(1).replace('.', ',')} Wh`;
  }
  if (kwh < 1) {
    return `${kwh.toFixed(3).replace('.', ',')} kWh`;
  }
  if (kwh < 100) {
    return `${kwh.toFixed(2).replace('.', ',')} kWh`;
  }
  return `${kwh.toFixed(1).replace('.', ',')} kWh`;
}

export function formatVnd(vnd: number, compact = false): string {
  if (!Number.isFinite(vnd) || vnd <= 0) return '0 ₫';
  if (compact && vnd >= 1_000_000) {
    return `${(vnd / 1_000_000).toFixed(2).replace('.', ',')} tr ₫`;
  }
  if (compact && vnd >= 100_000) {
    return `${Math.round(vnd / 1000).toLocaleString('vi-VN')}k ₫`;
  }
  if (vnd < 10 && vnd > 0) {
    return `${vnd.toFixed(1).replace('.', ',')} ₫`;
  }
  return `${Math.round(vnd).toLocaleString('vi-VN')} ₫`;
}

/**
 * Largest-remainder (Hamilton) integer apportionment so sibling rounded VND or percentage rows
 * ALWAYS sum strictly to their displayed total without losing/gaining 1–2 units to rounding drift.
 */
export function allocateLargestRemainder(values: number[], targetSum?: number): number[] {
  if (values.length === 0) return [];
  const clean = values.map((v) => (Number.isFinite(v) && v > 0 ? v : 0));
  const rawTotal = clean.reduce((a, b) => a + b, 0);
  const goal =
    targetSum !== undefined && Number.isFinite(targetSum)
      ? Math.max(0, Math.round(targetSum))
      : Math.round(rawTotal);

  if (goal === 0 || rawTotal <= 0) {
    return clean.map(() => 0);
  }

  const scale = goal / rawTotal;
  const scaled = clean.map((v) => v * scale);
  const floors = scaled.map((v) => Math.floor(v));
  let remainder = goal - floors.reduce((a, b) => a + b, 0);

  const order = scaled
    .map((v, i) => ({ i, frac: v - floors[i], raw: clean[i] }))
    .sort((a, b) => b.frac - a.frac || b.raw - a.raw || a.i - b.i);

  const out = [...floors];
  for (let k = 0; k < order.length && remainder > 0; k++) {
    out[order[k].i] += 1;
    remainder -= 1;
  }
  return out;
}

export function formatDurationVi(totalSeconds: number): string {
  const sec = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(sec / 3600);
  const m = Math.floor((sec % 3600) / 60);
  const s = sec % 60;
  if (h > 0) return `${h}g ${m}p`;
  if (m > 0) return `${m}p ${s > 0 && m < 10 ? `${s}s` : ''}`.trim();
  return `${s}s`;
}

export function formatLocalDateKey(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

const VI_WEEKDAYS = ['CN', 'T2', 'T3', 'T4', 'T5', 'T6', 'T7'];

export function formatShortDayLabel(dateKey: string): { weekday: string; dayMonth: string } {
  const [y, m, d] = dateKey.split('-').map(Number);
  const dt = new Date(y, (m || 1) - 1, d || 1);
  return {
    weekday: VI_WEEKDAYS[dt.getDay()] ?? '',
    dayMonth: `${d}/${m}`,
  };
}
