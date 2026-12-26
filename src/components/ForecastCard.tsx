import type { AppSettings } from '../types/telemetry';
import type { BillingCycleRange, ForecastSummary } from '../lib/tariff';
import { AnimatedNumber } from './AnimatedNumber';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';
import { ProgressBar, SurfaceCard, UiIcon } from '../ui';

interface ForecastCardProps {
  id?: string;
  forecast: ForecastSummary;
  settings: AppSettings;
  billingCycle: BillingCycleRange;
  monthKwh: number;
  monthCostVnd: number;
  todayActiveSec: number;
  peakWattsToday: number;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
}

export function ForecastCard({
  id,
  forecast,
  settings,
  billingCycle,
  monthKwh,
  monthCostVnd,
  todayActiveSec,
  peakWattsToday,
  onUpdateSettings,
}: ForecastCardProps) {
  const modeLabel =
    settings.tariffMode === 'fixed'
      ? `Giá cố định ${Math.round(settings.fixedRateVnd).toLocaleString('vi-VN')} ₫/kWh`
      : settings.tariffMode === 'evn-6-tier'
        ? `EVN 6 bậc + ${settings.vatPercent}% VAT`
        : `EVN 5 bậc + ${settings.vatPercent}% VAT`;

  const cyclePct = Math.min(100, Math.round((billingCycle.daysElapsed / billingCycle.daysInCycle) * 100));
  const nextResetShort = `${billingCycle.nextResetDateKey.slice(8, 10)}/${billingCycle.nextResetDateKey.slice(5, 7)}`;
  const trackedStartShort = forecast.trackedStartDateKey
    ? `${forecast.trackedStartDateKey.slice(8, 10)}/${forecast.trackedStartDateKey.slice(5, 7)}`
    : null;
  const hasPartialMonthData = forecast.untrackedDaysBeforeStart > 0 && Boolean(trackedStartShort);

  return (
    <div id={id}>
      <SurfaceCard padding="md" className="flex flex-col justify-between gap-4">
      <div className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="min-w-0">
            <h3 className="text-[15px] font-semibold tracking-tight text-[var(--text-primary)] whitespace-nowrap">
              Tiền điện và dự báo
            </h3>
            <p className="text-[11.5px] text-[var(--text-secondary)] mt-0.5 truncate">{modeLabel}</p>
          </div>
        </div>

        {/* ACTUAL CURRENT MONTH CUMULATIVE BOX (Day 1 -> Today) */}
        <div className="pt-1">
          <div className="flex flex-wrap items-center justify-between text-[12px]">
            <span className="font-semibold text-[var(--text-primary)]">
              {billingCycle.fullLabel}
            </span>
            <span className="font-mono-num font-semibold text-[var(--cat-display)]">
              {formatKwh(monthKwh)}
            </span>
          </div>
          <div className="mt-1 flex flex-wrap items-baseline justify-between">
            <AnimatedNumber
              value={monthCostVnd}
              formatter={(v) => formatVnd(v)}
              className="text-[26px] font-bold tracking-tight text-[var(--accent-cost)]"
            />
            <span className="text-[11px] text-[var(--text-secondary)] whitespace-nowrap">
              Ngày {billingCycle.daysElapsed}/{billingCycle.daysInCycle} · Kỳ mới {nextResetShort}
            </span>
          </div>
          <div className="mt-2">
            <ProgressBar value={cyclePct} color="var(--accent-energy)" size="sm" />
          </div>
          {hasPartialMonthData && (
            <div className="mt-2 text-[11.5px] text-[var(--text-secondary)]">
              Đo từ <strong className="text-[var(--text-primary)]">{trackedStartShort}</strong> · Thiếu {forecast.untrackedDaysBeforeStart} ngày đầu kỳ
            </div>
          )}
        </div>

        {/* PROJECTED END-OF-MONTH BOX (Actual so far + Remaining days of this cycle) */}
        <div className="rounded-[10px] bg-[var(--bg-subtle)]/55 p-3.5">
          <div className="flex flex-wrap items-center justify-between gap-2 text-[12px] text-[var(--text-secondary)]">
            <span className="font-semibold">
              {forecast.daysRemaining > 0
                ? `Cuối kỳ · Còn ${forecast.daysRemaining} ngày`
                : `Ngày cuối kỳ`}
            </span>
            <span className="font-mono-num text-[var(--text-primary)] font-medium whitespace-nowrap">
              ~{formatKwh(forecast.projectedMonthlyKwh)}
            </span>
          </div>
          <div className="mt-1 flex flex-wrap items-baseline justify-between gap-2">
            <AnimatedNumber
              value={forecast.projectedMonthlyBill.totalVnd}
              formatter={(v) => formatVnd(v)}
              className="text-[22px] font-bold tracking-tight text-[var(--text-primary)]"
            />
            <span className="font-mono-num text-[11px] text-[var(--cat-display)] whitespace-nowrap">
              +{formatVnd(forecast.projectedRemainingCostVnd)} còn lại
            </span>
          </div>

          {hasPartialMonthData && (
            <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--text-secondary)]">
              <span>Ước tính đủ tháng ({forecast.daysInMonth} ngày)</span>
              <span className="font-mono-num font-medium text-[var(--text-primary)] whitespace-nowrap">
                ~{formatVnd(forecast.steadyStateMonthlyBill.totalVnd)} ({formatKwh(forecast.steadyStateMonthlyKwh)})
              </span>
            </div>
          )}

          {/* Tier breakdown chips */}
          {forecast.projectedMonthlyBill.breakdown.length > 0 && (
            <div className="mt-2.5 flex flex-wrap gap-1.5">
              {forecast.projectedMonthlyBill.breakdown.map((b) => (
                <span
                  key={b.label}
                  className="inline-flex items-center gap-1 rounded-md bg-[var(--bg-elevated)] border border-[var(--border-hairline)] px-2 py-0.5 text-[11.5px] text-[var(--text-secondary)]"
                >
                  <span className="font-medium text-[var(--text-primary)]">{b.label.split('(')[0].trim()}</span>
                  <span className="font-mono-num">{formatKwh(b.kwh, true)}</span>
                </span>
              ))}
            </div>
          )}

          <div className="mt-3 pt-2.5 border-t border-[var(--border-hairline)] grid grid-cols-2 gap-3 text-[12px]">
            <div className="flex flex-wrap items-center justify-between">
              <span className="text-[var(--text-secondary)]">Mỗi ngày</span>
              <span className="font-mono-num font-semibold text-[var(--text-primary)]">
                {formatVnd(forecast.avgDailyCostVnd)}
              </span>
            </div>
            <div className="flex flex-wrap items-center justify-between">
              <span className="text-[var(--text-secondary)]">Dự kiến 1 năm</span>
              <span className="font-mono-num font-semibold text-[var(--text-primary)]">
                {formatVnd(forecast.projectedYearlyCostVnd, true)}
              </span>
            </div>
          </div>
        </div>
      </div>

      {/* Averages 2x2 Grid */}
      <div className="grid grid-cols-2 gap-2.5">
        <div className="py-1">
          <div className="flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)]">
            <UiIcon name="metric.time" size={14} className="text-[var(--text-secondary)]" />
            <span>Thời gian mỗi ngày</span>
          </div>
          <div className="mt-1 font-mono-num text-[17px] font-bold text-[var(--text-primary)]">
            {formatDurationVi(forecast.avgDailyHours * 3600)}
          </div>
          <div className="text-[11.5px] text-[var(--text-tertiary)] mt-0.5">
            Hôm nay: {formatDurationVi(todayActiveSec)}
          </div>
        </div>

        <div className="py-1">
          <div className="flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)]">
            <UiIcon name="metric.energy" size={14} className="text-[var(--text-secondary)]" />
            <span>Điện mỗi ngày</span>
          </div>
          <div className="mt-1 font-mono-num text-[17px] font-bold text-[var(--text-primary)]">
            {formatKwh(forecast.avgDailyKwh)}
          </div>
          <div className="text-[11.5px] text-[var(--text-tertiary)] mt-0.5">
            TB {formatWatts(forecast.avgWattsWhenOn, 0)} khi bật
          </div>
        </div>

        <div className="py-1">
          <div className="flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)]">
            <UiIcon name="trend.up" size={14} className="text-[var(--text-secondary)]" />
            <span>Công suất cao nhất</span>
          </div>
          <div className="mt-1 font-mono-num text-[17px] font-bold text-[var(--text-primary)]">
            {peakWattsToday > 0 ? formatWatts(peakWattsToday, 0) : 'Chưa có dữ liệu'}
          </div>
          <div className="text-[11.5px] text-[var(--text-tertiary)] mt-0.5">
            Đỉnh hôm nay
          </div>
        </div>

        <div className="py-1">
          <div className="flex items-center gap-1.5 text-[11.5px] text-[var(--text-secondary)]">
            <UiIcon name="timeframe.daily" size={14} className="text-[var(--text-secondary)]" />
            <span>Điện nền hộ gia đình</span>
          </div>
          <div className="mt-1 font-mono-num text-[17px] font-bold text-[var(--text-primary)]">
            {settings.tariffMode === 'fixed' ? 'Cố định' : `${settings.householdBaselineKwh} kWh`}
          </div>
          <div className="text-[11.5px] text-[var(--text-tertiary)] mt-0.5">
            {settings.tariffMode === 'fixed' ? 'Không tính lũy tiến' : 'Tiêu thụ nền ngoài PC'}
          </div>
        </div>
      </div>

      {/* Quick daily hours assumption slider when still on Day 1 */}
      {forecast.isExtrapolatedFromShortSample && (
        <div className="rounded-[12px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/40 px-3.5 py-2.5">
          <div className="flex flex-wrap items-center justify-between text-[11.5px]">
            <span className="text-[var(--text-secondary)]">
              Dự tính thời gian bật máy
            </span>
            <span className="font-mono-num font-semibold text-[var(--text-primary)]">
              {settings.assumedDailyHoursForForecast} giờ/ngày
            </span>
          </div>
          <input
            type="range"
            aria-label="Số giờ bật máy mỗi ngày dùng cho dự báo"
            aria-valuetext={`${settings.assumedDailyHoursForForecast} giờ mỗi ngày`}
            min={1}
            max={24}
            step={1}
            value={settings.assumedDailyHoursForForecast}
            onChange={(e) =>
              onUpdateSettings({ assumedDailyHoursForForecast: Number(e.target.value) })
            }
            className="mt-1.5 w-full accent-[#0A84FF] cursor-pointer h-4"
          />
        </div>
      )}
      </SurfaceCard>
    </div>
  );
}
