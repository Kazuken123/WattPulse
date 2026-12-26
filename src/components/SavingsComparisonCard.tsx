import { useMemo, useState } from 'react';
import type {
  CalibrationRecord,
  HistoryPayload,
  LiveSnapshot,
} from '../types/telemetry';
import {
  WORKLOAD_BUCKETS,
  computeHistoricalBeforeAfter,
} from '../lib/savingsModel';
import { getPowerModeProfile } from '../lib/powerModes';
import { formatKwh, formatVnd, formatWatts } from '../lib/format';
import { Button, ProgressBar, SegmentedControl, SurfaceCard, UiIcon } from '../ui';

function calibrationSummary(record: CalibrationRecord) {
  const delta = record.freedomWatts - record.setupWatts;
  const change = Math.abs(delta) < 0.05 ? 'Không đổi' : `${delta > 0 ? 'Giảm' : 'Tăng'} ${formatWatts(Math.abs(delta))}`;
  return `${record.bucketLabel} · ${record.appName} · Tự do (${record.freedomHz} Hz) ${formatWatts(record.freedomWatts)} → ${getPowerModeProfile(record.setupMode).name} (${record.setupHz} Hz) ${formatWatts(record.setupWatts)} · ${change}`;
}

interface SavingsComparisonCardProps {
  snapshot: LiveSnapshot | null;
  history: HistoryPayload;
  compact?: boolean;
  onOpenDetails?: () => void;
}

export function SavingsComparisonCard({
  snapshot,
  history,
  compact = false,
  onOpenDetails,
}: SavingsComparisonCardProps) {
  const [period, setPeriod] = useState<'today' | 'month'>('today');
  const [runningCalib, setRunningCalib] = useState(false);
  const [calibFeedback, setCalibFeedback] = useState<string | null>(null);

  const sav = snapshot?.savings;
  const profile = history.baselineProfile;

  const historical = useMemo(
    () => computeHistoricalBeforeAfter(history.days, profile?.setupStartedDateKey),
    [history.days, profile?.setupStartedDateKey]
  );

  const isCalibrating = runningCalib || Boolean(sav?.calibrating);

  const handleRunCalibration = async () => {
    if (isCalibrating) return;
    setRunningCalib(true);
    setCalibFeedback(null);
    try {
      const res = await window.wattpulse?.runBaselineCalibration();
      if (res?.ok && res.record) {
        setCalibFeedback(calibrationSummary(res.record));
      } else {
        setCalibFeedback(res?.error || 'Không thể đo đối chuẩn lúc này.');
      }
    } catch {
      setCalibFeedback('Không thể hoàn tất phép đo. Hãy thử lại.');
    } finally {
      setRunningCalib(false);
    }
  };

  const savedKwh = period === 'today' ? (sav?.todaySavedKwh ?? 0) : (sav?.monthSavedKwh ?? 0);
  const savedVnd = period === 'today' ? (sav?.todaySavedVnd ?? 0) : (sav?.monthSavedVnd ?? 0);
  const actualKwh = period === 'today' ? (snapshot?.todayKwh ?? 0) : (snapshot?.monthKwh ?? 0);
  const actualVnd = period === 'today' ? (snapshot?.todayCostVnd ?? 0) : (snapshot?.monthCostVnd ?? 0);
  const baselineKwh = period === 'today' ? (sav?.todayBaselineKwh ?? actualKwh) : (sav?.monthBaselineKwh ?? actualKwh);
  const baselineVnd = period === 'today' ? (sav?.todayBaselineVnd ?? actualVnd) : (sav?.monthBaselineVnd ?? actualVnd);
  const savedPct =
    baselineKwh > 0.0005 ? Math.round((savedKwh / baselineKwh) * 1000) / 10 : 0;

  const maxKwh = Math.max(actualKwh, baselineKwh);
  const actualBarPct = maxKwh > 0 ? (actualKwh / maxKwh) * 100 : 0;
  const baselineBarPct = maxKwh > 0 ? (baselineKwh / maxKwh) * 100 : 0;
  const isCalibrated =
    sav?.calibrationSource === 'app-bucket-calibrated' ||
    sav?.calibrationSource === 'bucket-calibrated';
  const hasInsufficientSamples =
    !sav ||
    (savedKwh < 0.0005 &&
      savedVnd < 1 &&
      !isCalibrated &&
      sav.calibrationSource !== 'at-baseline');
  const sourceBadge =
    sav?.calibrationSource === 'app-bucket-calibrated'
      ? { label: 'Đối chuẩn thực tế theo ứng dụng & tải', color: 'var(--accent-cost)' }
      : sav?.calibrationSource === 'bucket-calibrated'
        ? { label: 'Đối chuẩn thực tế theo mức tải', color: 'var(--accent-cost)' }
        : sav?.calibrationSource === 'at-baseline'
          ? { label: 'Đang ở chế độ Tự do', color: 'var(--accent-warn)' }
          : { label: 'Ước tính từ cảm biến (chưa đối chuẩn)', color: 'var(--accent-energy)' };

  const lastCalib = profile?.lastCalibration;

  return (
    <SurfaceCard padding="md" className="space-y-4">
      {/* Header */}
      <div className="flex flex-wrap items-start justify-between gap-2.5">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <UiIcon name="mode.eco" size={17} weight="fill" color="var(--accent-cost)" />
            <h3 className="text-[15px] font-semibold tracking-tight text-[var(--text-primary)] truncate">
              {isCalibrated ? 'Kết quả đối chuẩn tiết kiệm' : 'Tiết kiệm thực tế & đối chuẩn'}
            </h3>
          </div>
          <p className="text-[11.5px] text-[var(--text-secondary)] mt-0.5">
            {isCalibrated
              ? 'So sánh thực tế dựa trên dữ liệu đã đo đối chuẩn cùng mức tải CPU và GPU.'
              : 'Khác với dự toán chế độ nguồn phía trên — đo đối chuẩn 12 giây để có kết quả thực tế trên máy này.'}
          </p>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <SegmentedControl<'today' | 'month'>
            id={`savings-period-${compact ? 'c' : 'f'}`}
            size="sm"
            value={period}
            onChange={setPeriod}
            options={[
              { value: 'today', label: 'Hôm nay' },
              { value: 'month', label: 'Tháng này' },
            ]}
          />
        </div>
      </div>

      {/* Hero Saved Banner + Live Delta Pill */}
      <div className="space-y-3">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            {hasInsufficientSamples ? (
              <div className="flex flex-wrap items-center gap-2.5">
                <span className="text-[18px] font-semibold tracking-tight text-[var(--text-secondary)]">
                  Chưa đủ dữ liệu
                </span>
                <Button
                  variant="secondary"
                  size="xs"
                  leadingIcon="mode.balanced"
                  disabled={isCalibrating}
                  onClick={handleRunCalibration}
                >
                  {isCalibrating ? 'Đang đo…' : 'Đo trong 12 giây'}
                </Button>
              </div>
            ) : (
              <div className="flex flex-wrap items-baseline gap-2.5">
                <span className="font-mono-num text-[24px] font-bold tracking-tight text-[var(--accent-cost)]">
                  {formatVnd(savedVnd)}
                </span>
                <span className="font-mono-num text-[13.5px] font-semibold text-[var(--accent-energy)]">
                  {formatKwh(savedKwh, true)}
                </span>
                {savedPct > 0 && (
                  <span className="rounded-full bg-[var(--accent-cost-soft)] px-2 py-0.5 text-[11.5px] font-mono-num font-bold text-[var(--accent-cost)]">
                    -{savedPct.toFixed(1)}%
                  </span>
                )}
              </div>
            )}
          </div>

          <div className="text-right">
            <div
              className="inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-mono-num font-bold whitespace-nowrap"
              style={{
                background: (sav?.savedWattsNow ?? 0) > 0.5 ? 'rgba(48,209,88,0.16)' : 'var(--bg-subtle)',
                color: (sav?.savedWattsNow ?? 0) > 0.5 ? 'var(--accent-cost)' : 'var(--text-secondary)',
              }}
            >
              <UiIcon name="metric.energy" size={12} weight="fill" />
              {sav ? `Đang giảm ${formatWatts(sav.savedWattsNow, 1)}` : 'Chờ dữ liệu'}
            </div>
            <div className="mt-1 text-[11.5px] text-[var(--text-tertiary)] font-mono-num whitespace-nowrap">
              {formatWatts(snapshot?.wallWatts ?? 0, 1)} / Tự do {formatWatts(sav?.baselineWallWattsNow ?? snapshot?.wallWatts ?? 0, 1)}
            </div>
          </div>
        </div>

        {/* Visual Side-by-Side Comparison Bars: With Setup vs Without Setup */}
        <div className="space-y-2 pt-1">
          <div className="space-y-1">
            <div className="flex items-center justify-between text-[11.5px]">
              <span className="font-medium text-[var(--text-primary)]">Đã dùng</span>
              <span className="font-mono-num font-semibold text-[var(--accent-cost)]">
                {formatKwh(actualKwh, true)} · {formatVnd(actualVnd)}
              </span>
            </div>
            <ProgressBar
              value={Math.round(actualBarPct * 10) / 10}
              color="var(--accent-cost)"
              size="md"
            />
          </div>

          <div className="space-y-1">
            <div className="flex items-center justify-between text-[11.5px]">
              <span className="text-[var(--text-secondary)]">Tự do (ước tính)</span>
              <span className="font-mono-num text-[var(--text-secondary)]">
                {formatKwh(baselineKwh, true)} · {formatVnd(baselineVnd)}
              </span>
            </div>
            <ProgressBar
              value={baselineBarPct}
              color="var(--text-tertiary)"
              opacity={0.55}
              size="md"
            />
          </div>
        </div>

        {/* Active Workload Bucket & Calibration Confidence Strip */}
        <div className="pt-2 border-t border-[var(--border-hairline)] flex flex-wrap items-center justify-between gap-2 text-[11px]">
          <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
            <UiIcon name="mode.balanced" size={13} color="var(--cat-display)" />
            Mức tải hiện tại:{' '}
            <strong className="text-[var(--text-primary)]">{sav?.currentBucketLabel ?? 'Chờ dữ liệu'}</strong>
          </span>
          <span
            className="inline-flex items-center gap-1 font-semibold whitespace-nowrap"
            style={{ color: sourceBadge.color }}
          >
            <UiIcon name="check.circle" size={12} weight="fill" />
            {sav ? sourceBadge.label : 'Chưa có dữ liệu'}
          </span>
        </div>
      </div>

      {/* Compact mode footer shortcut */}
      {compact ? (
        <div className="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
          <span className="text-[var(--text-secondary)]">
            {historical.hasPreSetupData
              ? `Trước tối ưu (${historical.preSetupRangeLabel}): TB ${historical.preSetupAvgWatts} W`
              : 'Đo đối chuẩn trong 12 giây để so sánh.'}
          </span>
          {onOpenDetails && (
            <button
              type="button"
              onClick={onOpenDetails}
              className="font-semibold text-[var(--accent-energy)] hover:opacity-80 cursor-pointer whitespace-nowrap"
            >
              Xem chi tiết →
            </button>
          )}
        </div>
      ) : (
        <>
          <h4 className="text-[13px] font-semibold">Tiết kiệm hôm nay · Công suất giảm hiện tại</h4>
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
            <div className="rounded-[12px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/45 p-3">
              <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                <span className="inline-flex items-center gap-1"><UiIcon name="mode.balanced" size={12} /> Chế độ nguồn</span>
                <span className="font-mono-num font-bold text-[var(--accent-energy)]">{formatWatts(sav?.modeAndHzWattsNow ?? 0, 1)}</span>
              </div>
              <div className="mt-1 font-mono-num text-[14px] font-bold text-[var(--text-primary)]">
                {formatKwh(sav?.todaySavedModeKwh ?? 0, true)}
              </div>
              <div className="text-[11.5px] text-[var(--text-tertiary)]">
                Nguồn và tần số quét
              </div>
            </div>

            <div className="rounded-[12px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/45 p-3">
              <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                <span className="inline-flex items-center gap-1"><UiIcon name="metric.energy" size={12} color="var(--cat-peripheral)" /> Ứng dụng nền</span>
                <span className="font-mono-num font-bold text-[var(--cat-peripheral)]">{formatWatts(sav?.appMitigationWattsNow ?? 0, 1)}</span>
              </div>
              <div className="mt-1 font-mono-num text-[14px] font-bold text-[var(--text-primary)]">
                {formatKwh(sav?.todaySavedAppKwh ?? 0, true)}
              </div>
              <div className="text-[11.5px] text-[var(--text-tertiary)]">EcoQoS và tạm dừng</div>
            </div>

            <div className="rounded-[12px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/45 p-3">
              <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                <span className="inline-flex items-center gap-1"><UiIcon name="hw.monitor" size={12} color="var(--accent-cost)" /> Tắt màn hình</span>
                <span className="font-mono-num font-bold text-[var(--accent-cost)]">{formatWatts(sav?.monitorOffWattsNow ?? 0, 1)}</span>
              </div>
              <div className="mt-1 font-mono-num text-[14px] font-bold text-[var(--text-primary)]">
                {formatKwh(sav?.todaySavedMonitorKwh ?? 0, true)}
              </div>
              <div className="text-[11.5px] text-[var(--text-tertiary)]">
                Khi không dùng máy
              </div>
            </div>
          </div>

          {/* 1-Click 12-Second Real A/B Baseline Calibration Box */}
          <div className="rounded-[14px] border border-[#0A84FF]/30 bg-[#0A84FF]/8 p-3.5 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="min-w-0 flex-1">
                <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                  Đo đối chuẩn trong 12 giây
                </div>
                <p className="text-[11.5px] text-[var(--text-secondary)] mt-0.5 leading-snug">
                  Giữ nguyên tác vụ. WattPulse đo 6 giây ở chế độ Tự do, rồi 6 giây ở chế độ đã chọn. Nếu đang dùng Tự do, ứng dụng sẽ so sánh với Tiết kiệm rồi khôi phục Tự do.
                </p>
              </div>
              <Button
                variant="primary"
                size="sm"
                leadingIcon="mode.balanced"
                disabled={isCalibrating}
                onClick={handleRunCalibration}
                className="rounded-[11px]"
              >
                {isCalibrating ? 'Đang đo…' : 'Bắt đầu đo'}
              </Button>
            </div>

            {sav?.calibrationStepLabel && (
              <div className="text-[11.5px] font-medium text-[var(--cat-display)]">
                {sav.calibrationStepLabel.startsWith('Bước 1/2') ? 'Bước 1/2 · Đang đo ở chế độ Tự do…' : sav.calibrationStepLabel}
              </div>
            )}
            {calibFeedback && (
              <div role="status" className="rounded-[10px] bg-[var(--bg-subtle)] px-3 py-1.5 text-[11.5px] font-medium text-[var(--text-primary)]">
                {calibFeedback}
              </div>
            )}
            {!calibFeedback && lastCalib && (
              <div className="text-[11px] text-[var(--text-secondary)] font-mono-num">
                Lần đo gần nhất · {calibrationSummary(lastCalib)}
              </div>
            )}
          </div>

          {/* 5-Bucket Workload Calibration Table (Proves Idle Menu vs Combat separation!) */}
          <div className="rounded-[14px] border border-[var(--border-hairline)] overflow-hidden">
            <div className="px-3.5 py-2 bg-[var(--bg-subtle)]/55 border-b border-[var(--border-hairline)] flex items-center justify-between text-[11.5px]">
              <span className="font-semibold text-[var(--text-primary)]">
                Đối chuẩn theo mức tải
              </span>
              <span className="text-[11.5px] text-[var(--text-tertiary)]">
                Cập nhật khi dùng Tự do hoặc Auto-Boost
              </span>
            </div>
            <div className="divide-y divide-[var(--border-hairline)] text-[11.5px]">
              {WORKLOAD_BUCKETS.map((b) => {
                const base = profile?.buckets?.[b.id];
                const setup = profile?.setupBuckets?.[b.id];
                const isCur = sav?.currentBucketId === b.id;
                const diff =
                  base && setup && base.samples >= 3 && setup.samples >= 3
                    ? base.avgWallWatts - setup.avgWallWatts
                    : null;

                return (
                  <div
                    key={b.id}
                    className={`px-3.5 py-2 flex items-center justify-between gap-2 ${
                      isCur ? 'bg-[#0A84FF]/8' : ''
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="font-medium text-[var(--text-primary)] truncate">
                          {b.label}
                        </span>
                        {isCur && (
                          <span className="rounded-full bg-[#0A84FF]/20 px-1.5 py-0.5 text-[9.5px] font-bold text-[var(--cat-display)] shrink-0">
                            Hiện tại
                          </span>
                        )}
                      </div>
                      <div className="text-[11.5px] text-[var(--text-tertiary)] truncate">
                        {b.description}
                      </div>
                    </div>

                    <div className="flex items-center gap-4 font-mono-num shrink-0 text-right">
                      <div className="w-[82px]">
                        <div className="text-[10px] text-[var(--text-tertiary)]">Tự do</div>
                        <div className="font-semibold text-[var(--text-secondary)]">
                          {base && base.samples > 0 ? `${base.avgWallWatts.toFixed(0)} W` : 'Chưa đo'}
                        </div>
                      </div>
                      <div className="w-[74px]">
                        <div className="text-[10px] text-[var(--text-tertiary)]">Đã tối ưu</div>
                        <div className="font-semibold text-[var(--cat-display)]">
                          {setup && setup.samples > 0 ? `${setup.avgWallWatts.toFixed(0)} W` : '—'}
                        </div>
                      </div>
                      <div className="w-[72px]">
                        <div className="text-[10px] text-[var(--text-tertiary)]">Chênh lệch</div>
                        <div
                          className="font-bold"
                          style={{
                            color: diff !== null && diff > 0.5 ? 'var(--accent-cost)' : 'var(--text-tertiary)',
                          }}
                        >
                          {diff !== null
                            ? `${diff > 0 ? '-' : '+'}${Math.abs(diff).toFixed(1)} W`
                            : base && base.samples > 0
                              ? `${base.samples} mẫu`
                              : '—'}
                        </div>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>

          {/* Historical Pre-Setup Reference Comparison (Transparent & Honest) */}
          {historical.hasPreSetupData && (
            <div className="rounded-[12px] border border-[var(--border-hairline)] bg-[var(--bg-subtle)]/35 p-3 flex flex-wrap items-start justify-between gap-3 text-[11.5px]">
              <div className="flex items-start gap-2 min-w-0 flex-1">
                <UiIcon name="history" size={16} color="var(--cat-display)" className="mt-0.5" />
                <div>
                  <div className="font-semibold text-[var(--text-primary)]">
                    Trước khi tối ưu ({historical.preSetupRangeLabel} · {historical.preSetupDays} ngày)
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)] mt-0.5 leading-snug">
                    Công suất trung bình khi bật máy trước đây:{' '}
                    <strong className="font-mono-num text-[var(--text-primary)]">{historical.preSetupAvgWatts} W</strong>{' '}
                    và sau khi tối ưu:{' '}
                    <strong className="font-mono-num text-[var(--accent-cost)]">{historical.postSetupAvgWatts} W</strong>
                    {historical.wattDelta > 0.5
                      ? ` (thấp hơn ${historical.wattDelta.toFixed(1)} W · -${historical.wattDeltaPct.toFixed(1)}%)`
                      : ''}.{' '}
                    <span className="inline-flex items-center gap-0.5 text-[var(--text-tertiary)]">
                      <UiIcon name="info" size={11} /> Dữ liệu lịch sử chưa điều chỉnh theo mức tải.
                    </span>
                  </p>
                </div>
              </div>
            </div>
          )}
        </>
      )}
    </SurfaceCard>
  );
}
