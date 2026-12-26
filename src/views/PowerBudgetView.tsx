import { useState } from 'react';
import type {
  AppSettings,
  BudgetSettings,
  HistoryPayload,
  LiveSnapshot,
  PowerAutomationSettings,
  PowerModeId,
} from '../types/telemetry';
import {
  DEFAULT_BUDGET_SETTINGS,
  DEFAULT_POWER_AUTOMATION,
  POWER_MODES,
  computeBudgetProgress,
  estimateMonthlyVndForWatts,
  getPowerModeProfile,
  isAppProtected,
  resolveModeTargetHz,
} from '../lib/powerModes';
import { getCurrentBillingCycle } from '../lib/tariff';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';
import { SavingsComparisonCard } from '../components/SavingsComparisonCard';
import {
  AppIcon,
  Button,
  ChoiceChip,
  Collapsible,
  getPowerModeMeta,
  ProgressBar,
  SegmentedControl,
  SurfaceCard,
  Switch,
  UiIcon,
} from '../ui';

interface PowerBudgetViewProps {
  snapshot: LiveSnapshot | null;
  history: HistoryPayload;
  settings: AppSettings;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
}

function ProgressRow({ label, value, detail, percentage }: {
  label: string;
  value: string;
  detail?: string;
  percentage: number | null;
}) {
  const pct = percentage ?? 0;
  const color = pct >= 100 ? 'var(--accent-danger)' : pct >= 80 ? 'var(--accent-warn)' : 'var(--accent-energy)';
  return (
    <div className="space-y-1.5">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <span className="font-medium">{label}</span>
        <span className="font-mono-num">
          {value}
          {percentage !== null && <strong style={{ color }} className="ml-3">{Math.round(pct)}%</strong>}
        </span>
      </div>
      {percentage !== null && <ProgressBar value={pct} color={color} size="sm" />}
      {detail && <div className="text-[12px] text-[var(--text-secondary)]">{detail}</div>}
    </div>
  );
}

export function PowerBudgetView({ snapshot, history, settings, onUpdateSettings }: PowerBudgetViewProps) {
  const [applyingMode, setApplyingMode] = useState<PowerModeId | null>(null);
  const [busyApp, setBusyApp] = useState<string | null>(null);
  const [modeError, setModeError] = useState('');
  const [appError, setAppError] = useState('');
  const [alertFeedback, setAlertFeedback] = useState('');
  const [alertBusy, setAlertBusy] = useState(false);
  const [priorityAppsOpen, setPriorityAppsOpen] = useState(false);

  const pa = settings.powerAutomation ?? DEFAULT_POWER_AUTOMATION;
  const budgetCfg = settings.budget ?? DEFAULT_BUDGET_SETTINGS;
  const auto = snapshot?.automation;
  const billingCycle = getCurrentBillingCycle(new Date(), settings.billingStartDay);
  const budget = snapshot?.budget ?? computeBudgetProgress({
    monthSpentKwh: snapshot?.monthKwh ?? 0,
    monthSpentVnd: snapshot?.monthCostVnd ?? 0,
    todaySpentKwh: snapshot?.todayKwh ?? 0,
    todaySpentVnd: snapshot?.todayCostVnd ?? 0,
    todayActiveSec: snapshot?.todayActiveSec ?? 0,
    settings,
  });

  const updatePowerAuto = (patch: Partial<PowerAutomationSettings>) => {
    onUpdateSettings({ powerAutomation: { ...pa, ...patch } });
  };
  const updateBudget = (patch: Partial<BudgetSettings>) => {
    onUpdateSettings({ budget: { ...budgetCfg, ...patch } });
  };

  const handleSelectMode = async (mode: PowerModeId) => {
    setApplyingMode(mode);
    setModeError('');
    try {
      // The native command both applies the plan and emits the updated settings.
      if (!window.wattpulse) return updatePowerAuto({ activeMode: mode });
      const result = await window.wattpulse.applyPowerMode(mode);
      if (!result.ok) setModeError('Không thể áp dụng chế độ đã chọn.');
    } catch {
      setModeError('Không thể đổi chế độ nguồn. Hãy thử lại.');
    } finally {
      setApplyingMode(null);
    }
  };

  const turnOffMonitor = async () => {
    setModeError('');
    try {
      const result = await window.wattpulse?.triggerMonitorOff();
      if (!result?.ok) setModeError('Không thể tắt màn hình lúc này.');
    } catch {
      setModeError('Không thể tắt màn hình lúc này.');
    }
  };

  const handleApp = async (appKey: string, action: 'eco' | 'freeze' | 'restore' | 'protect') => {
    setBusyApp(appKey);
    setAppError('');
    try {
      if (action === 'protect') {
        if (!await window.wattpulse?.toggleProtectApp(appKey)) setAppError('Không thể đổi trạng thái bảo vệ.');
      } else {
        const result = await window.wattpulse?.mitigateApp(appKey, action);
        if (!result?.ok) setAppError('Không thể điều chỉnh ứng dụng. Kiểm tra xem ứng dụng còn chạy không.');
      }
    } catch {
      setAppError('Không thể áp dụng thay đổi cho ứng dụng này.');
    } finally {
      setBusyApp(null);
    }
  };

  const handleAlert = async (action: 'test' | 'dismiss' | 'restore', id?: string) => {
    setAlertBusy(true);
    setAlertFeedback('');
    try {
      if (action === 'test') {
        const result = await window.wattpulse?.sendTestNotification();
        setAlertFeedback(result?.ok ? 'Đã gửi thông báo thử.' : 'Không thể gửi thông báo thử.');
      } else if (action === 'restore') {
        const saved = await window.wattpulse?.restoreDismissedAlerts();
        setAlertFeedback(saved ? 'Đã bật lại các cảnh báo.' : 'Không thể bật lại cảnh báo.');
      } else if (id) {
        const saved = await window.wattpulse?.dismissAlert(id);
        setAlertFeedback(saved ? 'Đã tắt lời nhắc.' : 'Không thể tắt lời nhắc.');
      }
    } catch {
      setAlertFeedback('Không thể cập nhật thông báo. Hãy thử lại.');
    } finally {
      setAlertBusy(false);
    }
  };

  const wasteApps = auto?.detectedWasteApps ?? [];
  const activeAlerts = auto?.activeAlerts ?? [];
  const dismissedAlertCount = budgetCfg.dismissedAlertIds?.length ?? 0;
  const supportedRates = auto?.supportedRefreshRates?.filter((rate) => rate >= 48) ?? [];
  const maxHz = supportedRates.length ? Math.max(...supportedRates) : null;
  const effectiveMode: PowerModeId = auto?.effectiveMode ?? pa.activeMode;
  const isAutoBoosted = Boolean(auto?.gameBoostActive) && effectiveMode !== pa.activeMode;
  const boostBadgeLabel = auto?.boostReason ? `Auto-Boost · ${auto.boostReason}` : 'Auto-Boost';
  const profile = getPowerModeProfile(pa.activeMode);
  const useKwh = budgetCfg.monthlyGoalType === 'kwh';
  const customBoostKeys = pa.customBoostAppKeys ?? [];
  const runningApps = new Map((snapshot?.apps ?? [])
    .filter((app) => !['windows-system', 'wattpulse', 'explorer'].includes(app.appKey))
    .map((app) => [app.appKey.toLowerCase(), app.name]));
  // Pinned apps must stay removable when closed or outside the top eight.
  const boostKeys = new Set([...Array.from(runningApps.keys()).slice(0, 8), ...customBoostKeys.map((k) => k.toLowerCase())]);
  const boostKeyList = Array.from(boostKeys);
  const pinnedBoostCount = boostKeyList.filter((key) =>
    customBoostKeys.some((k) => k.toLowerCase() === key)
  ).length;
  const shouldCollapseBoostApps = boostKeyList.length > 5;

  const handleToggleBoostApp = (key: string, pinned: boolean) => {
    const next = pinned
      ? customBoostKeys.filter((k) => k.toLowerCase() !== key)
      : [...customBoostKeys, key];
    updatePowerAuto({ customBoostAppKeys: next });
  };

  return (
    <div className="space-y-5 pb-6 text-[13px]">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-[24px] font-semibold tracking-tight">Tiết kiệm & hạn mức</h1>
        <div className="flex flex-wrap items-center gap-3">
          {auto && (
            <div className="flex flex-wrap items-center gap-2 text-[12px] text-[var(--text-secondary)]">
              {auto.gameBoostActive && (
                <span
                  className="inline-flex items-center gap-1 rounded-full bg-[var(--accent-energy-soft)] px-2.5 py-0.5 text-[11.5px] font-semibold text-[var(--accent-energy)] whitespace-nowrap"
                  title={`Đang tạm chuyển sang ${getPowerModeProfile(effectiveMode).name} (${boostBadgeLabel})`}
                >
                  <UiIcon name="mode.freedom" size={12} weight="fill" />
                  {boostBadgeLabel}
                </span>
              )}
              <span className="whitespace-nowrap">
                {{ high: 'High Performance', saver: 'Power Saver', balanced: 'Balanced' }[auto.activePowerPlan]}
                {auto.currentRefreshHz > 0 && ` · ${auto.currentRefreshHz} Hz`}
              </span>
            </div>
          )}
          <Button
            variant="secondary"
            size="sm"
            leadingIcon="hw.monitor"
            onClick={turnOffMonitor}
            title={`Tắt màn hình và giữ máy chạy${snapshot && snapshot.displayWatts > 5 ? ` (khoảng ${formatWatts(snapshot.displayWatts, 0)})` : ''}`}
          >
            Tắt màn hình
          </Button>
        </div>
      </div>

      <SurfaceCard padding="md" className="space-y-4">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="text-[16px] font-semibold">Chế độ nguồn</h2>
            {isAutoBoosted && (
              <span className="text-[12px] text-[var(--text-secondary)]">
                Đang áp dụng <strong className="text-[var(--text-primary)]">{getPowerModeProfile(effectiveMode).name}</strong> · Đã lưu{' '}
                <strong className="text-[var(--accent-energy)]">{profile.name}</strong>
              </span>
            )}
          </div>
          <p className="text-[12px] text-[var(--text-secondary)]">
            Dự toán mỗi tháng so với Tự do khi dùng {settings.assumedDailyHoursForForecast || 8} giờ/ngày
          </p>
        </div>
        <div className="grid grid-cols-2 min-[970px]:grid-cols-4 gap-2.5">
          {POWER_MODES.map((m) => {
            const selected = pa.activeMode === m.id;
            const isEffective = effectiveMode === m.id;
            const meta = getPowerModeMeta(m.id);
            const targetHz =
              pa.allowRefreshRateSwitch && supportedRates.length > 1
                ? resolveModeTargetHz(m.id, supportedRates)
                : null;
            const [low, high] = m.estSavingsWatts.map((watts) => Math.round(estimateMonthlyVndForWatts(
              watts, settings.assumedDailyHoursForForecast || 8, snapshot?.monthKwh ?? 0, settings, billingCycle.daysInCycle
            )));
            return (
              <button
                key={m.id}
                type="button"
                disabled={applyingMode !== null}
                aria-pressed={selected}
                onClick={() => handleSelectMode(m.id)}
                className={`flex min-w-0 cursor-pointer flex-col justify-between gap-3 rounded-xl border px-3.5 py-3.5 text-left transition-colors ${
                  isEffective
                    ? 'border-[var(--accent-energy)] bg-[var(--accent-energy-soft)]/85'
                    : selected
                      ? 'border-[var(--accent-energy)]/55 bg-[var(--bg-subtle)]/70 hover:bg-[var(--bg-hover)]'
                      : 'border-[var(--border-hairline)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-hover)]'
                }`}
              >
                <div className="space-y-2">
                  <div className="flex w-full items-center gap-1.5 min-w-0">
                    <UiIcon
                      name={meta.iconName}
                      size={18}
                      weight={isEffective || selected ? 'fill' : 'duotone'}
                      color={isEffective || selected ? meta.accentVar : 'var(--text-secondary)'}
                    />
                    <span className="truncate text-[14px] font-semibold text-[var(--text-primary)]">
                      {m.name}
                    </span>
                    {isEffective && (
                      <UiIcon
                        name="check.circle"
                        size={17}
                        weight="fill"
                        color="var(--accent-energy)"
                        className="ml-auto shrink-0"
                      />
                    )}
                  </div>

                  {isAutoBoosted && (isEffective || selected) && (
                    <div>
                      <span
                        className={`inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-semibold whitespace-nowrap ${
                          isEffective
                            ? 'bg-[var(--accent-energy)]/15 text-[var(--accent-energy)]'
                            : 'bg-[var(--bg-elevated)] border border-[var(--border-strong)] text-[var(--text-secondary)]'
                        }`}
                      >
                        {isEffective ? 'Đang áp dụng · Auto-Boost' : 'Đã chọn'}
                      </span>
                    </div>
                  )}

                  <div className="space-y-0.5 text-[12px] leading-snug text-[var(--text-secondary)]">
                    <div className="flex flex-wrap items-center gap-x-1.5">
                      <span>
                        {m.vampireThresholdW && pa.autoSaverEnabled
                          ? `${m.id === 'ultra' || pa.autoSaverAction === 'freeze' ? 'Tạm dừng' : 'Giảm tải'} từ ${m.vampireThresholdW} W`
                          : 'Không tự giảm tải'}
                      </span>
                    </div>
                    <div>
                      {m.afkMonitorOffMin && pa.autoMonitorOffEnabled
                        ? `Tắt màn sau ${m.afkMonitorOffMin} phút`
                        : 'Không tự tắt màn hình'}
                    </div>
                    <div className="pt-0.5 text-[11px] text-[var(--text-tertiary)] flex flex-wrap items-center gap-x-1">
                      <span className="truncate">{m.windowsPlanLabel}</span>
                      {targetHz !== null && (
                        <>
                          <span>·</span>
                          <span className="font-mono-num whitespace-nowrap">{targetHz} Hz</span>
                        </>
                      )}
                    </div>
                  </div>
                </div>

                <div className="mt-auto border-t border-[var(--border-hairline)] pt-2">
                  <div className="text-[10.5px] text-[var(--text-tertiary)]">
                    {isAutoBoosted && selected
                      ? 'Chọn lại để hủy Auto-Boost'
                      : high > 0
                        ? 'Dự toán tiết kiệm / tháng'
                        : 'Mốc so sánh'}
                  </div>
                  <div
                    className={`mt-0.5 text-[12.5px] font-semibold font-mono-num whitespace-nowrap ${
                      high > 0 ? 'text-[var(--accent-cost)]' : 'text-[var(--text-secondary)]'
                    }`}
                  >
                    {applyingMode === m.id
                      ? 'Đang áp dụng…'
                      : high > 0
                        ? `${low.toLocaleString('vi-VN')}–${formatVnd(high)}`
                        : 'Mức tham chiếu'}
                  </div>
                </div>
              </button>
            );
          })}
        </div>
        {modeError && <div role="alert" className="text-[var(--accent-danger)]">{modeError}</div>}

        <div className="grid grid-cols-1 gap-x-8 gap-y-4 border-t border-[var(--border-hairline)] pt-4 md:grid-cols-2">
          <Switch
            label="Auto-Boost"
            description="Tạm chuyển sang Tự do khi chơi game hoặc chạy tác vụ đã chọn."
            checked={pa.autoGameBoost}
            onChange={(autoGameBoost) => updatePowerAuto({ autoGameBoost })}
          />
          <Switch
            label="Tự đổi tần số quét"
            description={
              maxHz && supportedRates.length > 1
                ? `Điều chỉnh theo chế độ, tối đa ${maxHz} Hz.`
                : maxHz
                  ? `Màn hình hiện chỉ hỗ trợ ${maxHz} Hz.`
                  : 'Chưa có thông tin tần số quét.'
            }
            checked={pa.allowRefreshRateSwitch}
            onChange={(allowRefreshRateSwitch) => updatePowerAuto({ allowRefreshRateSwitch })}
          />
          <Switch
            label="Tự giảm tải ứng dụng nền"
            description={
              profile.vampireThresholdW
                ? `${pa.autoSaverAction === 'freeze' || profile.id === 'ultra' ? 'Tạm dừng' : 'Bật EcoQoS cho'} ứng dụng dùng từ ${profile.vampireThresholdW} W trong 22 giây.`
                : 'Không áp dụng trong chế độ Tự do.'
            }
            checked={pa.autoSaverEnabled}
            onChange={(autoSaverEnabled) => updatePowerAuto({ autoSaverEnabled })}
          />
          <Switch
            label="Tự tắt màn hình"
            description={
              profile.afkMonitorOffMin
                ? `Sau ${profile.afkMonitorOffMin} phút không thao tác trong chế độ ${profile.name}.`
                : 'Không áp dụng trong chế độ Tự do.'
            }
            checked={pa.autoMonitorOffEnabled}
            onChange={(autoMonitorOffEnabled) => updatePowerAuto({ autoMonitorOffEnabled })}
          />
        </div>

        {pa.autoGameBoost && (
          <div className="space-y-2.5 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex flex-wrap items-center gap-2">
              <span className="mr-1 text-[12px] text-[var(--text-secondary)]">Auto-Boost ngoài trò chơi</span>
              {[
                { label: 'Dựng phim và render', active: pa.autoBoostRender ?? true, onClick: () => updatePowerAuto({ autoBoostRender: !(pa.autoBoostRender ?? true) }) },
                { label: 'Video toàn màn hình', active: pa.autoBoostVideo ?? true, onClick: () => updatePowerAuto({ autoBoostVideo: !(pa.autoBoostVideo ?? true) }) },
              ].map((chip) => (
                <ChoiceChip
                  key={chip.label}
                  active={chip.active}
                  leadingIcon={chip.active ? 'check' : 'plus'}
                  onClick={chip.onClick}
                >
                  {chip.label}
                </ChoiceChip>
              ))}
            </div>
            {boostKeyList.length > 0 && (
              <div className="space-y-2">
                {shouldCollapseBoostApps ? (
                  <>
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <span className="text-[12px] text-[var(--text-secondary)]">
                        Ứng dụng ưu tiên{' '}
                        <span className="font-mono-num text-[var(--text-tertiary)]">
                          ({pinnedBoostCount > 0 ? `${pinnedBoostCount} đã chọn · ` : ''}{boostKeyList.length} gợi ý)
                        </span>
                      </span>
                      <Button
                        variant="ghost"
                        size="xs"
                        aria-expanded={priorityAppsOpen}
                        onClick={() => setPriorityAppsOpen((v) => !v)}
                        trailingIcon={
                          <UiIcon
                            name="caret.down"
                            size={12}
                            weight="bold"
                            rotate={priorityAppsOpen ? 180 : 0}
                          />
                        }
                      >
                        {priorityAppsOpen ? 'Thu gọn' : `Xem danh sách (${boostKeyList.length})`}
                      </Button>
                    </div>
                    <Collapsible open={priorityAppsOpen}>
                      <div className="flex flex-wrap items-center gap-1.5 pt-1">
                        {boostKeyList.map((key) => {
                          const pinned = customBoostKeys.some((k) => k.toLowerCase() === key);
                          return (
                            <ChoiceChip
                              key={key}
                              active={pinned}
                              leadingIcon={pinned ? 'check' : 'plus'}
                              onClick={() => handleToggleBoostApp(key, pinned)}
                              className="max-w-full"
                            >
                              <span className="truncate">{runningApps.get(key) ?? key}</span>
                            </ChoiceChip>
                          );
                        })}
                      </div>
                    </Collapsible>
                  </>
                ) : (
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="mr-1 text-[12px] text-[var(--text-secondary)]">Ứng dụng ưu tiên</span>
                    {boostKeyList.map((key) => {
                      const pinned = customBoostKeys.some((k) => k.toLowerCase() === key);
                      return (
                        <ChoiceChip
                          key={key}
                          active={pinned}
                          leadingIcon={pinned ? 'check' : 'plus'}
                          onClick={() => handleToggleBoostApp(key, pinned)}
                          className="max-w-full"
                        >
                          <span className="truncate">{runningApps.get(key) ?? key}</span>
                        </ChoiceChip>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
      </SurfaceCard>

      <div className="grid grid-cols-1 items-start gap-5 min-[1230px]:grid-cols-[1.2fr_1fr]">
        <SurfaceCard padding="md" className="min-w-0 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-[16px] font-semibold">Hạn mức sử dụng</h2>
            <span className="text-[12px] text-[var(--text-secondary)]">
              {billingCycle.shortLabel} · {billingCycle.daysInCycle} ngày
            </span>
          </div>

          <ProgressRow label="Hôm nay" percentage={budget.todayPct}
            value={`${formatVnd(budget.todaySpentVnd)} / ${formatVnd(budget.dailyCapVnd)}`}
            detail={`${formatKwh(budget.todaySpentKwh)} / ${formatKwh(budget.dailyCapKwh)}`} />
          <ProgressRow label="Kỳ này" percentage={budget.monthPct}
            value={`${formatVnd(budget.monthSpentVnd)} / ${formatVnd(budget.monthlyGoalVnd)}`}
            detail={`${formatKwh(budget.monthSpentKwh)} / ${formatKwh(budget.monthlyGoalKwh)}`} />
          <ProgressRow label="Thời gian bật máy hôm nay"
            percentage={budgetCfg.dailyTimeCapEnabled ? budget.todayTimePct : null}
            value={formatDurationVi(budget.todayActiveSec) + (budgetCfg.dailyTimeCapEnabled ? ` / ${budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ` : '')} />

          {budget.nextTierLabel && budget.kwhToNextTier != null && (
            <div className="text-[12px] text-[var(--text-secondary)]">
              Còn <strong className="text-[var(--text-primary)]">{formatKwh(budget.kwhToNextTier)}</strong> đến {budget.nextTierLabel}
              {budget.nextTierRateVnd != null && ` · ${formatVnd(budget.nextTierRateVnd)}/kWh`}
            </div>
          )}

          <div className="space-y-3 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex items-center justify-between gap-3">
              <span className="font-medium">Mục tiêu tháng</span>
              <SegmentedControl<'vnd' | 'kwh'> id="goal-unit" size="sm" value={budgetCfg.monthlyGoalType}
                onChange={(monthlyGoalType) => updateBudget({ monthlyGoalType })}
                options={[{ value: 'vnd', label: 'Tiền điện' }, { value: 'kwh', label: 'kWh' }]} />
            </div>
            <label className="flex items-center gap-4">
              <input type="range" min={useKwh ? 10 : 30000} max={useKwh ? 250 : 600000} step={useKwh ? 5 : 10000}
                aria-label={useKwh ? 'Mục tiêu tháng theo kWh' : 'Mục tiêu tiền điện tháng'}
                aria-valuetext={useKwh ? `${budgetCfg.monthlyGoalKwh} kWh` : formatVnd(budgetCfg.monthlyGoalVnd)}
                value={useKwh ? budgetCfg.monthlyGoalKwh : budgetCfg.monthlyGoalVnd}
                onChange={(e) => updateBudget(useKwh ? { monthlyGoalKwh: Number(e.target.value) } : { monthlyGoalVnd: Number(e.target.value) })}
                className="min-w-0 flex-1 cursor-pointer accent-[var(--accent-energy)]" />
              <span className="font-mono-num font-semibold text-[var(--accent-energy)]">
                {useKwh ? `${budgetCfg.monthlyGoalKwh} kWh` : formatVnd(budgetCfg.monthlyGoalVnd)}
              </span>
            </label>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium">Chia hạn mức ngày</span>
              <SegmentedControl<'adaptive' | 'even'> id="cap-strategy" size="sm" value={budgetCfg.dailyCapStrategy}
                onChange={(dailyCapStrategy) => updateBudget({ dailyCapStrategy })}
                options={[{ value: 'adaptive', label: 'Tự cân đối' }, { value: 'even', label: 'Chia đều' }]} />
            </div>
            <p className="text-[12px] text-[var(--text-secondary)]">
              {budgetCfg.dailyCapStrategy === 'adaptive'
                ? 'Chia phần ngân sách còn lại cho số ngày còn lại trong kỳ.'
                : 'Mỗi ngày có cùng hạn mức trong suốt kỳ tính điện.'}
            </p>
            <Switch
              size="sm"
              label="Giới hạn thời gian bật máy"
              checked={budgetCfg.dailyTimeCapEnabled}
              onChange={(dailyTimeCapEnabled) => updateBudget({ dailyTimeCapEnabled })}
            />
            {budgetCfg.dailyTimeCapEnabled && (
              <label className="flex items-center gap-4">
                <input type="range" min={1} max={20} step={0.5} value={budgetCfg.dailyTimeCapHours}
                  aria-label="Số giờ bật máy mỗi ngày" aria-valuetext={`${budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ`}
                  onChange={(e) => updateBudget({ dailyTimeCapHours: Number(e.target.value) })}
                  className="min-w-0 flex-1 cursor-pointer accent-[var(--accent-energy)]" />
                <span className="font-mono-num font-semibold text-[var(--accent-energy)]">
                  {budgetCfg.dailyTimeCapHours.toLocaleString('vi-VN')} giờ/ngày
                </span>
              </label>
            )}
          </div>

          <div className="space-y-3 border-t border-[var(--border-hairline)] pt-4">
            <div className="flex items-center justify-between gap-3">
              <h3 className="font-semibold">Thông báo Windows</h3>
              <Button variant="secondary" size="sm" leadingIcon="bell" disabled={alertBusy} onClick={() => handleAlert('test')}>
                Gửi thử
              </Button>
            </div>
            <div className="grid grid-cols-1 gap-x-6 gap-y-3 sm:grid-cols-2">
              <Switch
                size="sm"
                label="Bật thông báo"
                checked={budgetCfg.notifyEnabled}
                onChange={(notifyEnabled) => updateBudget({ notifyEnabled })}
              />
              <Switch
                size="sm"
                label="Báo mức 80% và 100% ngày"
                checked={budgetCfg.notifyDaily80 && budgetCfg.notifyDaily100}
                onChange={(next) => updateBudget({ notifyDaily80: next, notifyDaily100: next })}
              />
              <Switch
                size="sm"
                label="Báo hạn mức tháng và bậc EVN"
                checked={budgetCfg.notifyMonthlyAndTier}
                onChange={(notifyMonthlyAndTier) => updateBudget({ notifyMonthlyAndTier })}
              />
              <Switch
                size="sm"
                label="Tự bật Tiết kiệm khi hết hạn mức ngày"
                checked={budgetCfg.autoEcoOnDailyCap}
                onChange={(autoEcoOnDailyCap) => updateBudget({ autoEcoOnDailyCap })}
              />
            </div>
            {budgetCfg.autoEcoOnDailyCap && !budgetCfg.notifyDaily100 && (
              <p className="text-[12px] text-[var(--cat-peripheral)]">Bật báo hạn mức ngày để tự chuyển sang Tiết kiệm.</p>
            )}
            <p className="text-[12px] text-[var(--text-secondary)]">
              Chế độ {profile.name} nhắc lại sau {profile.notifyRepeatWarningMin} phút
              {profile.notifyRepeatCriticalMin !== profile.notifyRepeatWarningMin && `, sau ${profile.notifyRepeatCriticalMin} phút khi vượt hạn mức`}.
            </p>

            {activeAlerts.map((alert) => (
              <div key={alert.id} className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--bg-subtle)] p-3">
                <div className="min-w-0">
                  <div className="font-medium">{alert.title}</div>
                  <div className="mt-1 text-[12px] text-[var(--text-secondary)]">
                    Nhắc mỗi {alert.reminderIntervalMin} phút · Đã gửi {alert.sendCount} lần
                  </div>
                </div>
                <Button variant="secondary" size="sm" disabled={alertBusy} onClick={() => handleAlert('dismiss', alert.id)}>
                  Tắt lời nhắc
                </Button>
              </div>
            ))}
            {dismissedAlertCount > 0 && (
              <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
                <span>Đã tắt {dismissedAlertCount} cảnh báo</span>
                <Button variant="secondary" size="sm" disabled={alertBusy} onClick={() => handleAlert('restore')}>
                  Bật lại tất cả
                </Button>
              </div>
            )}
            {alertFeedback && <p role="status" className="text-[12px] text-[var(--text-secondary)]">{alertFeedback}</p>}
          </div>
        </SurfaceCard>

        <div className="min-w-0 space-y-5">
          <SurfaceCard padding="md" className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2 className="text-[16px] font-semibold">Ứng dụng chạy nền</h2>
              <SegmentedControl<'eco' | 'freeze'> id="auto-saver-action" size="sm" value={pa.autoSaverAction}
                onChange={(autoSaverAction) => updatePowerAuto({ autoSaverAction })}
                options={[{ value: 'eco', label: 'EcoQoS' }, { value: 'freeze', label: 'Tạm dừng' }]} />
            </div>
            <p className="text-[12px] text-[var(--text-secondary)]">
              EcoQoS giảm mức ưu tiên của tiến trình. Chế độ Siêu tiết kiệm luôn dùng Tạm dừng khi tự giảm tải.
            </p>
            <div className="grid grid-cols-2 gap-3 border-y border-[var(--border-hairline)] py-3 text-[12px] text-[var(--text-secondary)]">
              <div>
                Tiết kiệm hôm nay (ước tính)
                <div className="mt-1 text-[13px] font-semibold font-tabular text-[var(--accent-cost)]">
                  {auto ? `${Math.round(auto.estimatedSavedWhToday ?? 0)} Wh · ${formatVnd(auto.estimatedSavedVndToday)}` : 'Chưa có dữ liệu'}
                </div>
              </div>
              <div>
                Điện dùng khi vắng mặt
                <div className="mt-1 text-[13px] font-semibold font-tabular text-[var(--text-primary)]">
                  {auto ? `${Math.round(auto.afkWasteWhToday ?? 0)} Wh · ${formatVnd(auto.afkWasteVndToday)}` : 'Chưa có dữ liệu'}
                </div>
              </div>
            </div>

            {wasteApps.length === 0 ? (
              <p className="text-[12px] text-[var(--text-secondary)]">
                {auto ? 'Không có ứng dụng nền nào dùng từ 6 W.' : 'Đang chờ dữ liệu từ cảm biến…'}
              </p>
            ) : (
              <div className="divide-y divide-[var(--border-hairline)]">
                {wasteApps.map((app) => {
                  const appIcon = history.appIcons[app.appKey] ?? app.iconBase64;
                  const locked = isAppProtected(app.appKey, []);
                  return (
                    <div key={app.appKey} className="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div className="flex min-w-0 flex-1 items-center gap-2.5">
                        <AppIcon src={appIcon} size="sm" />
                        <div className="min-w-0">
                          <div className="truncate font-medium" title={app.name}>{app.name}</div>
                          <div className="text-[12px] text-[var(--text-secondary)]">
                            {app.mitigation === 'frozen' ? 'Tạm dừng' : formatWatts(app.liveWatts)} · ~{formatVnd(app.monthlyVndImpact, true)}/tháng
                            {app.mitigation === 'eco' && ' · EcoQoS'}
                          </div>
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        {app.mitigation !== 'none' ? (
                          <Button variant="secondary" size="sm" leadingIcon="play" disabled={busyApp !== null}
                            onClick={() => handleApp(app.appKey, 'restore')} title={`Khôi phục ${app.name}`}>
                            Khôi phục
                          </Button>
                        ) : !app.isProtected && (
                          <>
                            <Button variant="secondary" size="sm" leadingIcon="hw.cpu" disabled={busyApp !== null}
                              onClick={() => handleApp(app.appKey, 'eco')} title={`Bật EcoQoS cho ${app.name}`}>
                              Eco
                            </Button>
                            <Button variant="secondary" size="sm" leadingIcon="snowflake" disabled={busyApp !== null}
                              onClick={() => handleApp(app.appKey, 'freeze')} title={`Tạm dừng ${app.name}`}>
                              Tạm dừng
                            </Button>
                          </>
                        )}
                        <Button variant="secondary" size="icon" active={app.isProtected} disabled={busyApp !== null || locked}
                          onClick={() => handleApp(app.appKey, 'protect')}
                          aria-label={`Bảo vệ ${app.name}`}
                          title={locked ? 'Ứng dụng hệ thống luôn được bảo vệ' : app.isProtected ? 'Bỏ bảo vệ' : 'Không tự động giảm tải ứng dụng này'}
                          className="aria-pressed:text-[var(--accent-energy)]">
                          <UiIcon name={app.isProtected ? 'shield' : 'shield.off'} size={15} weight={app.isProtected ? 'fill' : 'regular'} />
                        </Button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
            {appError && <p role="alert" className="text-[var(--accent-danger)]">{appError}</p>}
          </SurfaceCard>
          <SurfaceCard padding="md" className="space-y-3">
            <h2 className="flex items-center gap-2 text-[15px] font-semibold">
              <UiIcon name="history" size={17} /> Nhật ký tự động
            </h2>
            {(auto?.recentLogs ?? []).length === 0 ? (
              <p className="text-[12px] text-[var(--text-secondary)]">Chưa có hoạt động tự động trong phiên này.</p>
            ) : (
              <div className="ios-scroll max-h-[230px] space-y-2 overflow-y-auto">
                {auto?.recentLogs.slice(0, 6).map((log, i) => (
                  <div key={`${log.ts}-${i}`} className="flex items-start gap-3 text-[12px]">
                    <span className="font-mono-num shrink-0 text-[var(--text-tertiary)]">
                      {new Date(log.ts).toLocaleTimeString('vi-VN', { hour: '2-digit', minute: '2-digit' })}
                    </span>
                    <span className="text-[var(--text-secondary)]">{log.message}</span>
                  </div>
                ))}
              </div>
            )}
            <p className="text-[12px] text-[var(--text-tertiary)]">WattPulse khôi phục các ứng dụng khi thoát.</p>
          </SurfaceCard>
        </div>
      </div>

      <SavingsComparisonCard snapshot={snapshot} history={history} />
    </div>
  );
}
