export function formatWatts(w: number, decimals = 1): string {
  if (!Number.isFinite(w)) return '0 W';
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
