import { useState } from 'react';
import type {
  AppSettings,
  HistoryPayload,
  HudPreviewId,
  SleepTrackingSettings,
  SmartPlugProvider,
  SmartPlugSettings,
  TariffMode,
} from '../types/telemetry';
import type { EnterpriseUnenrollRequest } from '../types/enterprise';
import {
  describePrivacyTier,
  ENTERPRISE_NOT_SYNCED_SUMMARY,
  ENTERPRISE_SYNCED_FIELDS,
  isEmployeeTariffLocked,
} from '../lib/enterpriseClient';
import { EVN_5_TIER_2026, EVN_6_TIER_LEGACY, getCurrentBillingCycle } from '../lib/tariff';
import { DEFAULT_SMART_PLUG_SETTINGS } from '../lib/powerModes';
import { DEFAULT_SLEEP_TRACKING_SETTINGS } from '../lib/sleepEnergy';
import { hudActivities } from '../lib/hudMascot';
import { GUIDE_STEPS } from '../lib/tutorialGuide';
import { ActivityArt, ActivityIcon } from '../components/ActivityArt';
import { formatVnd } from '../lib/format';
import { SelectDropdown } from '../components/SelectDropdown';
import { EnterpriseUnenrollModal } from '../components/EnterpriseUnenrollModal';
import {
  Button,
  ChoiceChip,
  Collapsible,
  Modal,
  PageTransition,
  SegmentedControl,
  SurfaceCard,
  Switch,
  TextInput,
  UiIcon,
} from '../ui';

export type SettingsSectionId = 'tariff' | 'hud' | 'devices' | 'system' | 'data' | 'account' | 'guide';

interface SettingsViewProps {
  section: SettingsSectionId;
  onSectionChange: (section: SettingsSectionId) => void;
  onReplayGuide: (index: number) => void;
  previewScene?: HudPreviewId | null;
  settings: AppSettings;
  history: HistoryPayload;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
  onOpenModeSelector?: () => Promise<void> | void;
  onSyncEnterpriseNow?: () => Promise<{ ok: boolean; error?: string }>;
  onUnenrollEnterprise?: (
    req: EnterpriseUnenrollRequest,
  ) => Promise<{ ok: boolean; error?: string; requiresTotp?: boolean }>;
  onLocalEnterpriseOptOut?: () => Promise<{ ok: boolean; error?: string }>;
}

const PSU_PRESETS = [
  { label: '80+ White (82%)', eff: 0.82 },
  { label: '80+ Bronze (85%)', eff: 0.85 },
  { label: '80+ Gold (90%)', eff: 0.9 },
  { label: '80+ Platinum (92%)', eff: 0.92 },
  { label: '80+ Titanium (94%)', eff: 0.94 },
];

const heading = 'text-[16px] font-semibold';
const hint = 'text-[12px] leading-relaxed text-[var(--text-secondary)]';
const range = 'w-full cursor-pointer accent-[var(--accent-energy)]';
const HUD_PREVIEWS = [
  { id: 'balanced', label: 'Cân bằng', row: 0 },
  { id: 'freedom', label: 'Tự do', row: 1 },
  { id: 'eco', label: 'Tiết kiệm', row: 2 },
  { id: 'ultra', label: 'Siêu tiết kiệm', row: 3 },
  { id: 'game', label: 'Chơi game', row: 4 },
  { id: 'edit', label: 'Dựng video', row: 6 },
  { id: 'render', label: 'Render', row: 5 },
  { id: 'video', label: 'Xem video', row: 7 },
] as const;

function FixedPrice({
  value,
  disabled,
  onChange,
}: {
  value: number;
  disabled?: boolean;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const candidate = Number(draft ?? value);
  const invalid = !Number.isInteger(candidate) || candidate < 500 || candidate > 20000;
  const commit = () => {
    if (disabled || draft === null || invalid) return;
    if (value !== candidate) onChange(candidate);
    setDraft(null);
  };

  return (
    <div className="space-y-3">
      <label className="flex items-center justify-between gap-3 font-medium">
        Đơn giá cố định (₫/kWh)
        <TextInput
          type="number"
          min={500}
          max={20000}
          step={1}
          disabled={disabled}
          value={draft ?? value}
          invalid={invalid}
          aria-describedby="rate-hint"
          onChange={(e) => setDraft(e.target.value)}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === 'Enter') commit();
            if (e.key === 'Escape') setDraft(null);
          }}
          className="w-36 text-right font-mono-num"
        />
      </label>
      <div className="flex flex-wrap gap-2">
        {[3000, 3500, 3800, 4000, 4500].map((v) => (
          <ChoiceChip
            key={v}
            size="sm"
            disabled={disabled}
            active={candidate === v}
            onClick={() => {
              if (disabled) return;
              setDraft(null);
              onChange(v);
            }}
          >
            {formatVnd(v)}
          </ChoiceChip>
        ))}
      </div>
      <p id="rate-hint" role="status" className={invalid ? 'text-[12px] text-[var(--accent-danger)]' : hint}>
        {disabled
          ? 'Đơn giá đang được khóa theo chính sách doanh nghiệp từ Enterprise Server.'
          : invalid
          ? `Nhập số nguyên từ 500 đến 20.000 ₫. Đơn giá đang áp dụng là ${formatVnd(value)}/kWh.`
          : 'Nhấn Enter hoặc rời ô nhập để lưu. Nhấn Esc để hủy.'}
      </p>
    </div>
  );
}

export function SettingsView({
  section,
  onSectionChange,
  onReplayGuide,
  previewScene,
  settings,
  history,
  onUpdateSettings,
  onOpenModeSelector,
  onSyncEnterpriseNow,
  onUnenrollEnterprise,
  onLocalEnterpriseOptOut,
}: SettingsViewProps) {
  const [resetOpen, setResetOpen] = useState(false);
  const [unenrollOpen, setUnenrollOpen] = useState(false);
  const [plugConfigOpen, setPlugConfigOpen] = useState(
    Boolean(settings.smartPlug?.enabled)
  );
  const [entSyncBusy, setEntSyncBusy] = useState(false);
  const [entSyncMsg, setEntSyncMsg] = useState('');
  const [dataBusy, setDataBusy] = useState<'export' | 'reset' | null>(null);
  const [dataMsg, setDataMsg] = useState('');
  const [syncBusy, setSyncBusy] = useState<'quick' | 'srum' | null>(null);
  const [syncMsg, setSyncMsg] = useState('');
  const [hudMsg, setHudMsg] = useState('');
  const [plugDraft, setPlugDraft] = useState<Partial<SmartPlugSettings> | null>(null);
  const [plugTesting, setPlugTesting] = useState(false);
  const [plugTestMsg, setPlugTestMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const smartPlug = { ...(settings.smartPlug ?? DEFAULT_SMART_PLUG_SETTINGS), ...plugDraft };
  const sleepTracking: SleepTrackingSettings = {
    ...DEFAULT_SLEEP_TRACKING_SETTINGS,
    ...(settings.sleepTracking ?? {}),
  };
  const [sleepWattsDraft, setSleepWattsDraft] = useState<string | null>(null);
  const [monStandbyDraft, setMonStandbyDraft] = useState<string | null>(null);
  const [otherStripDraft, setOtherStripDraft] = useState<string | null>(null);

  const updateSleepTracking = (patch: Partial<SleepTrackingSettings>) => {
    onUpdateSettings({ sleepTracking: { ...sleepTracking, ...patch } });
  };

  // Avoid writing a partial address or token to the running poller on every keypress.
  const updateSmartPlug = (patch: Partial<SmartPlugSettings>) => {
    setPlugTestMsg(null);
    onUpdateSettings({ smartPlug: { ...smartPlug, ...patch } });
    setPlugDraft(null);
  };
  const plugField = (key: 'host' | 'username' | 'password' | 'jsonPowerPath' | 'jsonEnergyPath') => ({
    value: smartPlug[key] ?? '',
    onChange: (event: React.ChangeEvent<HTMLInputElement>) => {
      setPlugTestMsg(null);
      setPlugDraft({ [key]: event.target.value });
    },
    onBlur: () => {
      if (plugDraft) updateSmartPlug(plugDraft);
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLInputElement>) => {
      if (event.key === 'Enter') event.currentTarget.blur();
      if (event.key === 'Escape') setPlugDraft(null);
    },
  });

  const handleTestSmartPlug = async () => {
    setPlugTesting(true);
    setPlugTestMsg(null);
    try {
      const res = await window.wattpulse?.testSmartPlug?.(smartPlug);
      if (res?.ok && typeof res.watts === 'number') {
        const values = [
          `${res.watts.toLocaleString('vi-VN')} W`,
          res.voltageV != null && `${res.voltageV.toLocaleString('vi-VN')} V`,
          res.currentA != null && `${res.currentA.toLocaleString('vi-VN')} A`,
        ];
        setPlugTestMsg({ ok: true, text: `Đã kết nối · ${values.filter(Boolean).join(' · ')}` });
      } else {
        setPlugTestMsg({ ok: false, text: res?.error || 'Không đọc được công suất. Hãy kiểm tra địa chỉ ổ cắm.' });
      }
    } catch {
      setPlugTestMsg({ ok: false, text: 'Không thể kiểm tra kết nối. Hãy thử lại.' });
    } finally {
      setPlugTesting(false);
    }
  };

  const runSync = async (mode: 'quick' | 'srum') => {
    setSyncBusy(mode);
    setSyncMsg('');
    try {
      if (mode === 'quick') {
        const result = await window.wattpulse?.syncTaskManagerQuick();
        setSyncMsg(result?.message || (result ? 'Đã đồng bộ lịch sử Windows.' : 'Không thể đồng bộ lịch sử Windows.'));
      } else {
        const result = await window.wattpulse?.syncTaskManagerSrum();
        setSyncMsg(result?.ok ? result.status?.message || 'Đã đồng bộ SRUM.' : result?.error || 'Chưa thể đồng bộ SRUM.');
      }
    } catch {
      setSyncMsg('Không thể đồng bộ. Hãy kiểm tra quyền truy cập và thử lại.');
    } finally {
      setSyncBusy(null);
    }
  };

  const handleExport = async () => {
    setDataBusy('export');
    setDataMsg('');
    try {
      const result = await window.wattpulse?.exportHistoryCsv();
      if (result?.ok) setDataMsg(result.path ? `Đã lưu CSV tại ${result.path}` : 'Đã lưu tệp CSV.');
      else if (!result) setDataMsg('Không thể xuất lịch sử.');
    } catch {
      setDataMsg('Không thể lưu tệp CSV. Hãy chọn thư mục khác.');
    } finally {
      setDataBusy(null);
    }
  };

  const handleReset = async () => {
    setDataBusy('reset');
    try {
      const reset = await window.wattpulse?.resetHistory();
      if (reset) setSyncMsg('');
      setDataMsg(reset ? 'Đã xóa lịch sử đo.' : 'Không thể xóa lịch sử đo.');
    } catch {
      setDataMsg('Không thể xóa lịch sử đo.');
    } finally {
      setDataBusy(null);
      setResetOpen(false);
    }
  };

  const snapHud = async () => {
    setHudMsg('');
    try {
      if (!window.wattpulse) return setHudMsg('Không thể đổi vị trí HUD.');
      await window.wattpulse.snapHudTopRight();
      setHudMsg('Đã đưa HUD về góc trên bên phải.');
    } catch {
      setHudMsg('Không thể đổi vị trí HUD.');
    }
  };

  const triggerHudPreview = async (scene: HudPreviewId) => {
    setHudMsg('');
    try {
      if (!window.wattpulse?.previewHudScene) {
        setHudMsg('Chỉ khả dụng trên ứng dụng WattPulse desktop.');
        return;
      }
      const result = await window.wattpulse.previewHudScene(scene);
      if (!result.ok) setHudMsg('Không thể xem thử hiệu ứng HUD lúc này.');
    } catch {
      setHudMsg('Không thể xem thử hiệu ứng HUD lúc này.');
    }
  };

  const activeTiers = settings.tariffMode === 'evn-6-tier' ? EVN_6_TIER_LEGACY : EVN_5_TIER_2026;
  const vatMult = 1 + settings.vatPercent / 100;
  const cycle = getCurrentBillingCycle(new Date(), settings.billingStartDay);
  const hasTiers = settings.tariffMode !== 'fixed';
  const genericPlug = smartPlug.provider === 'generic-http';
  const hasPlugCreds = Boolean(
    smartPlug.username?.trim() || smartPlug.password?.trim() || smartPlug.hasPassword,
  );
  const plugHostTrimmed = smartPlug.host.trim();
  const plugInsecureWithCreds =
    hasPlugCreds && Boolean(plugHostTrimmed) && !/^https:\/\//i.test(plugHostTrimmed);
  const enterprise = settings.enterprise;
  const isEnterpriseEmployee = enterprise?.appMode === 'enterprise_employee';
  const enterpriseInsecureHttp = Boolean(
    enterprise?.serverUrl && /^http:\/\//i.test(enterprise.serverUrl.trim()),
  );
  const tariffLocked = isEmployeeTariffLocked(enterprise);
  const privacyInfo = describePrivacyTier(enterprise?.policy?.privacyTier);
  const showSmartPlugForm = smartPlug.enabled || plugConfigOpen;

  const handleLocalEnterpriseOptOut = async () => {
    if (!onLocalEnterpriseOptOut) return;
    setEntSyncBusy(true);
    setEntSyncMsg('');
    try {
      const res = await onLocalEnterpriseOptOut();
      setEntSyncMsg(
        res.ok
          ? 'Đã ngừng đồng bộ và xóa token Enterprise trên máy này (lịch sử đo được giữ nguyên).'
          : res.error || 'Không thể xóa cấu hình Enterprise cục bộ.',
      );
    } finally {
      setEntSyncBusy(false);
    }
  };

  const handleEnterpriseSync = async () => {
    if (!onSyncEnterpriseNow) return;
    setEntSyncBusy(true);
    setEntSyncMsg('');
    try {
      const res = await onSyncEnterpriseNow();
      setEntSyncMsg(
        res.ok
          ? 'Đã đồng bộ dữ liệu điện năng mới nhất lên máy chủ công ty.'
          : res.error || 'Chưa đồng bộ được với máy chủ công ty.',
      );
    } finally {
      setEntSyncBusy(false);
    }
  };

  return (
    <div className="space-y-4 pb-6 text-[13px]">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-[24px] font-semibold tracking-tight">Cài đặt</h1>
        <SegmentedControl<SettingsSectionId>
          id="settings-section-nav"
          size="sm"
          value={section}
          onChange={onSectionChange}
          options={[
            { value: 'tariff', label: 'Giá điện', icon: 'metric.cost' },
            { value: 'hud', label: 'HUD', icon: 'eye' },
            { value: 'devices', label: 'Thiết bị', icon: 'hw.psu' },
            { value: 'system', label: 'Hệ thống', icon: 'nav.settings' },
            { value: 'data', label: 'Dữ liệu', icon: 'history' },
            { value: 'account', label: 'Tài khoản', icon: 'enterprise.building' },
            { value: 'guide', label: 'Hướng dẫn', icon: 'info' },
          ]}
        />
      </div>

      <PageTransition pageKey={`settings-${section}`}>
      {section === 'guide' && (
        <SurfaceCard padding="md" className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className={heading}>Hướng dẫn sử dụng &amp; HUD</h2>
              <p className={hint}>Chọn bài bạn muốn xem hoặc bắt đầu từ bước đầu tiên.</p>
            </div>
            <Button variant="primary" leadingIcon="play" aria-haspopup="dialog" onClick={() => onReplayGuide(0)}>
              Xem từ đầu
            </Button>
          </div>
          <ol className="divide-y divide-[var(--border-hairline)] border-t border-[var(--border-hairline)]">
            {GUIDE_STEPS.map(({ lesson, scene }, index) => {
              const row = hudActivities[scene].row;
              return (
                <li key={scene} data-activity={row} className="py-1">
                  <Button className="w-full" variant="ghost" aria-haspopup="dialog" aria-label={lesson}
                    onClick={() => onReplayGuide(index)}>
                    <span className="flex w-full items-center gap-3 text-left">
                      <span className="hidden w-24 shrink-0 sm:block"><ActivityArt row={row} animate={false} /></span>
                      <span className="flex-1 whitespace-normal text-[13px] font-semibold text-[var(--text-primary)]">
                        <span className="block text-[11.5px] text-[var(--pixel-accent)]">Bài {index + 1}</span>
                        {lesson}
                      </span>
                      <UiIcon name="caret.right" size={16} />
                    </span>
                  </Button>
                </li>
              );
            })}
          </ol>
        </SurfaceCard>
      )}
      {section === 'tariff' && (
      <SurfaceCard padding="md" className="space-y-4">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div className="flex items-center gap-2">
            <h2 className={heading}>Biểu giá điện</h2>
            {tariffLocked && (
              <span className="inline-flex items-center gap-1 rounded-full bg-[var(--accent-cost-soft)] px-2.5 py-0.5 text-[11px] font-semibold text-[var(--accent-cost)]">
                <UiIcon name="enterprise.lock" size={12} />
                Do công ty quản lý
              </span>
            )}
          </div>
          <span className={hint}>Kỳ hiện tại {cycle.rangeLabel} · {cycle.daysInCycle} ngày</span>
        </div>
        <SegmentedControl<TariffMode> id="tariff-mode" value={settings.tariffMode}
          disabled={tariffLocked}
          onChange={(tariffMode) => onUpdateSettings({ tariffMode })} fullWidth
          options={[
            { value: 'evn-5-tier', label: 'EVN 5 bậc (QĐ 2892)' },
            { value: 'evn-6-tier', label: 'EVN 6 bậc (QĐ 1279)' },
            { value: 'fixed', label: 'Giá cố định' },
          ]} />

        <div className="grid grid-cols-1 gap-5 min-[950px]:grid-cols-[minmax(240px,0.78fr)_minmax(360px,1.22fr)]">
          <div className="min-w-0 space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2 font-medium">
              <span>Ngày bắt đầu kỳ điện</span>
              <SelectDropdown<number>
                ariaLabel="Ngày bắt đầu kỳ điện"
                align="right"
                disabled={tariffLocked}
                value={settings.billingStartDay || 1}
                onChange={(billingStartDay) => onUpdateSettings({ billingStartDay })}
                className="min-w-[126px]"
                options={Array.from({ length: 28 }, (_, i) => ({
                  value: i + 1,
                  label: `Ngày ${i + 1}`,
                }))}
              />
            </div>
            {hasTiers ? (
              <>
                <div className="space-y-2">
                  <div className="font-medium">Thuế GTGT (VAT)</div>
                  <div className="grid grid-cols-3 gap-2" role="group" aria-label="Thuế GTGT">
                    {[0, 8, 10].map((v) => (
                      <ChoiceChip
                        key={v}
                        size="sm"
                        disabled={tariffLocked}
                        active={settings.vatPercent === v}
                        onClick={() => !tariffLocked && onUpdateSettings({ vatPercent: v })}
                      >
                        {v}%
                      </ChoiceChip>
                    ))}
                  </div>
                </div>
                <div className="space-y-2">
                  <label htmlFor="baseline" className="flex flex-wrap items-baseline justify-between gap-1 font-medium">
                    Điện nền mỗi tháng
                    <span className="font-mono-num text-[var(--accent-energy)]">{settings.householdBaselineKwh} kWh</span>
                  </label>
                  <input id="baseline" type="range" min={0} max={700} step={10} value={settings.householdBaselineKwh}
                    aria-valuetext={`${settings.householdBaselineKwh} kWh`} aria-describedby="baseline-hint"
                    onChange={(e) => onUpdateSettings({ householdBaselineKwh: Number(e.target.value) })} className={range} />
                  <p id="baseline-hint" className={hint}>
                    Nhập lượng điện cả nhà dùng ngoài PC để tính bậc giá. Chọn 0 nếu PC có công tơ riêng.
                  </p>
                </div>
              </>
            ) : (
              <p className={hint}>Một đơn giá cho toàn bộ điện năng PC sử dụng trong kỳ, không cộng thêm thuế.</p>
            )}
          </div>

          {hasTiers ? (
            <div className="min-w-0">
              <table className="w-full text-[12px] font-tabular">
                <caption className="sr-only">Đơn giá mỗi kWh theo bậc tiêu thụ</caption>
                <thead className="bg-[var(--bg-subtle)] text-[var(--text-secondary)]">
                  <tr>
                    <th scope="col" className="rounded-l-lg px-3 py-2.5 text-left font-medium">Bậc giá</th>
                    <th scope="col" className="px-2 py-2.5 text-right font-medium">Trước VAT</th>
                    <th scope="col" className="rounded-r-lg px-3 py-2.5 text-right font-medium">Sau VAT</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[var(--border-hairline)]">
                  {activeTiers.map((tier) => (
                    <tr key={tier.label}>
                      <th scope="row" className="px-3 py-2.5 text-left font-normal">{tier.label}</th>
                      <td className="px-2 py-2.5 text-right text-[var(--text-secondary)]">{formatVnd(tier.priceVnd)}</td>
                      <td className="px-3 py-2.5 text-right font-semibold text-[var(--accent-cost)]">{formatVnd(tier.priceVnd * vatMult)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <p className="mt-1 text-right text-[12px] text-[var(--text-secondary)]">Đơn giá cho 1 kWh</p>
            </div>
          ) : (
            <FixedPrice
              value={settings.fixedRateVnd}
              disabled={tariffLocked}
              onChange={(fixedRateVnd) => onUpdateSettings({ fixedRateVnd })}
            />
          )}
        </div>
      </SurfaceCard>
      )}

      {section === 'hud' && (
      <SurfaceCard padding="md" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className={heading}>Bảng nổi (HUD)</h2>
          <div className="flex flex-wrap gap-2">
            <Button variant="subtle" leadingIcon="play" aria-haspopup="dialog" onClick={() => onReplayGuide(0)}>
              Xem lại hướng dẫn sử dụng &amp; HUD
            </Button>
            <Button variant="secondary" size="sm" leadingIcon="snap" onClick={snapHud}>
              Đưa về góc trên bên phải
            </Button>
          </div>
        </div>
        <div className="grid grid-cols-1 gap-x-7 gap-y-3 md:grid-cols-3">
          <Switch label="Hiển thị HUD" checked={settings.hudVisible} onChange={(hudVisible) => onUpdateSettings({ hudVisible })} />
          <Switch label="Hiển thị chi tiết" checked={settings.hudExpanded} onChange={(hudExpanded) => onUpdateSettings({ hudExpanded })} />
          <Switch label="Cho phép nhấp xuyên" checked={settings.hudClickThrough} onChange={(hudClickThrough) => onUpdateSettings({ hudClickThrough })} />
        </div>
        <p className={hint}>
          Trên Windows, nhấn <strong>Ctrl + Shift + W</strong> để ẩn hoặc hiện HUD. {settings.hudClickThrough ? 'Giữ Alt và nhấp' : 'Nhấp'} để đánh thức HUD, sau đó kéo để di chuyển hoặc cuộn để chỉnh độ rộng. Nhấp lần nữa để mở WattPulse.
          {settings.hudPosition && ` Vị trí đã lưu (${settings.hudPosition.x}, ${settings.hudPosition.y}).`}
        </p>
        {hudMsg && <p role="status" className={hint}>{hudMsg}</p>}
        <div className="grid grid-cols-1 gap-x-7 gap-y-3 border-t border-[var(--border-hairline)] pt-4 md:grid-cols-3">
          {([
            { key: 'hudIdleOpacity', label: 'Độ rõ khi chờ', value: settings.hudIdleOpacity ?? 0.35, min: 0.15, max: 0.75, step: 0.01 },
            { key: 'hudOpacity', label: 'Độ rõ khi thao tác', value: settings.hudOpacity, min: 0.75, max: 1, step: 0.01 },
            { key: 'hudWidth', label: 'Chiều rộng', value: settings.hudWidth ?? 412, min: 340, max: 540, step: 1 },
          ] as const).map((item) => {
            const display = item.key === 'hudWidth' ? `${Math.round(item.value)} px` : `${Math.round(item.value * 100)}%`;
            return (
              <label key={item.key} className="space-y-2">
                <span className="flex items-center justify-between gap-2 text-[12px]">
                  {item.label}
                  <span className="font-mono-num font-semibold">{display}</span>
                </span>
                <input type="range" min={item.min} max={item.max} step={item.step} value={item.value} aria-valuetext={display}
                  aria-label={item.label} onChange={(e) => onUpdateSettings({ [item.key]: Number(e.target.value) })} className={range} />
              </label>
            );
          })}
        </div>
        <div className="space-y-2.5 border-t border-[var(--border-hairline)] pt-4">
          <div className="flex items-center justify-between">
            <h3 className="font-medium">Xem thử hoạt họa trên HUD</h3>
            {previewScene && settings.hudVisible && (
              <button type="button" className="text-xs text-[var(--text-secondary)] underline underline-offset-2"
                onClick={() => triggerHudPreview('standard')}>Dừng xem thử</button>
            )}
          </div>
          <div className="grid grid-cols-4 gap-2" role="group" aria-label="Xem thử chế độ HUD">
            {HUD_PREVIEWS.map((item) => {
              const row = item.row;
              const active = settings.hudVisible && previewScene === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  data-activity={row}
                  disabled={!settings.hudVisible}
                  aria-pressed={active}
                  onClick={() => triggerHudPreview(item.id)}
                  className="pixel-preview min-w-0 rounded-[6px] border p-1.5 text-xs font-semibold"
                >
                  <ActivityArt row={row} animate={active} />
                  <span className="mt-2 flex items-center justify-center gap-1.5">
                    <span className="text-[var(--pixel-accent)]"><ActivityIcon row={row} size={14} /></span>
                    {item.label}
                  </span>
                </button>
              );
            })}
          </div>
          <p className={hint} role="status">
            {!settings.hudVisible
              ? 'Bật Hiển thị HUD để xem thử.'
              : previewScene && previewScene !== 'standard'
                ? `Đang xem thử “${HUD_PREVIEWS.find(item => item.id === previewScene)?.label}” trong 10 giây. Chế độ nguồn vẫn giữ nguyên.`
                : 'Mèo robot hoạt động liên tục theo chế độ hiện tại. Hoạt ảnh tạm dừng khi ẩn HUD hoặc bật giảm chuyển động.'}
          </p>
        </div>
      </SurfaceCard>
      )}

      {section === 'devices' && (
      <div className="space-y-4">
        <SurfaceCard padding="md" className="space-y-4">
          <h2 className={heading}>Bộ nguồn (PSU)</h2>
          <p className={hint}>Chọn hiệu suất và công suất định mức để ước tính điện lấy từ ổ cắm.</p>
          <div className="flex flex-wrap gap-2" role="group" aria-label="Hiệu suất nguồn">
            {PSU_PRESETS.map((p) => (
              <ChoiceChip
                key={p.label}
                size="sm"
                active={Math.abs(settings.psuEfficiency - p.eff) < 0.005}
                onClick={() => onUpdateSettings({ psuEfficiency: p.eff })}
              >
                {p.label}
              </ChoiceChip>
            ))}
          </div>
          <div className="flex items-center justify-between gap-2 font-medium">
            <span>Công suất định mức</span>
            <SelectDropdown<number>
              ariaLabel="Công suất định mức"
              align="right"
              value={settings.psuRatedWatts ?? 650}
              onChange={(psuRatedWatts) => onUpdateSettings({ psuRatedWatts })}
              className="min-w-[108px]"
              options={Array.from(new Set([450, 550, 650, 750, 850, 1000, settings.psuRatedWatts ?? 650]))
                .sort((a, b) => a - b)
                .map((w) => ({ value: w, label: `${w} W` }))}
            />
          </div>
        </SurfaceCard>

        <SurfaceCard padding="md" className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className={heading}>Ổ cắm thông minh</h2>
              <p className={hint}>
                {smartPlug.enabled
                  ? 'Đang bật đo công suất trực tiếp qua mạng LAN.'
                  : 'Đang tắt. Bạn có thể cấu hình và kiểm tra kết nối trước khi bật.'}
              </p>
            </div>
            <div className="flex items-center gap-3">
              {!smartPlug.enabled && (
                <Button
                  variant="secondary"
                  size="sm"
                  aria-expanded={plugConfigOpen}
                  onClick={() => setPlugConfigOpen((v) => !v)}
                >
                  {plugConfigOpen ? 'Thu gọn cấu hình' : 'Cấu hình và kiểm tra'}
                </Button>
              )}
              <Switch
                label="Đo qua mạng LAN"
                checked={smartPlug.enabled}
                onChange={(enabled) => {
                  if (enabled) setPlugConfigOpen(true);
                  updateSmartPlug({ enabled });
                }}
              />
            </div>
          </div>

          <Collapsible open={showSmartPlugForm}>
            <fieldset disabled={plugTesting} className="min-w-0 space-y-3 border-t border-[var(--border-hairline)] pt-4">
              <legend className="sr-only">Cấu hình ổ cắm</legend>
              <SegmentedControl<SmartPlugProvider> id="smart-plug-provider" size="sm" fullWidth value={smartPlug.provider}
                onChange={(provider) => {
                  if (provider === smartPlug.provider) return;
                  const path = smartPlug.jsonPowerPath?.trim();
                  const useDefault = provider === 'generic-http' && (!path || path === 'apower' || path === 'current_power');
                  updateSmartPlug(useDefault ? { provider, jsonPowerPath: 'StatusSNS.ENERGY.Power' } : { provider });
                }}
                options={[
                  { value: 'shelly', label: 'Shelly Gen2 / Gen3' },
                  { value: 'tapo', label: 'Tapo P110 / P115' },
                  { value: 'generic-http', label: 'HTTP JSON / Tasmota' },
                ]} />

              <div className="grid grid-cols-1 gap-3 md:grid-cols-[1.5fr_1fr_110px]">
                <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  {genericPlug ? 'URL trả về JSON' : smartPlug.provider === 'tapo' ? 'IP hoặc URL cầu nối Tapo' : 'Địa chỉ IP của ổ cắm'}
                  <TextInput
                    type="text"
                    spellCheck={false}
                    {...plugField('host')}
                    placeholder={genericPlug ? 'http://192.168.1.60/cm?cmnd=Status%208' : smartPlug.provider === 'tapo' ? 'http://192.168.1.55:8080/power' : '192.168.1.50'}
                  />
                </label>
                {genericPlug ? (
                  <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                    Đường dẫn công suất trong JSON
                    <TextInput type="text" spellCheck={false} {...plugField('jsonPowerPath')} placeholder="StatusSNS.ENERGY.Power" />
                  </label>
                ) : (
                  <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                    Tài khoản (tùy chọn)
                    <TextInput type="text" spellCheck={false} autoComplete="off" {...plugField('username')} />
                  </label>
                )}
                <div className="flex flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  <span>Chu kỳ đọc</span>
                  <SelectDropdown<number>
                    ariaLabel="Chu kỳ đọc"
                    align="right"
                    disabled={plugTesting}
                    value={smartPlug.pollIntervalSec || 2}
                    onChange={(pollIntervalSec) => updateSmartPlug({ pollIntervalSec })}
                    className="w-full"
                    options={[
                      { value: 1, label: '1 giây' },
                      { value: 2, label: '2 giây' },
                      { value: 5, label: '5 giây' },
                    ]}
                  />
                </div>
              </div>
              {plugInsecureWithCreds && (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--ui-radius-sm)] border border-[var(--accent-warn)]/40 bg-[var(--bg-subtle)] p-3 text-[12px] text-[var(--accent-warn)]">
                  <span>
                    Ổ cắm đang có tài khoản/mật khẩu nhưng địa chỉ chưa dùng <code>https://</code>. WattPulse sẽ không gửi thông tin xác thực qua HTTP; hãy đổi sang <code>https://</code> hoặc xóa mật khẩu để dùng LAN không xác thực.
                  </span>
                  <Button
                    size="xs"
                    variant="secondary"
                    onClick={() => updateSmartPlug({ username: '', password: '' })}
                  >
                    Xóa thông tin xác thực
                  </Button>
                </div>
              )}
              <div className="flex flex-wrap items-end justify-between gap-3">
                <label className="flex min-w-0 flex-1 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  {genericPlug
                    ? 'Bearer token của Home Assistant (tùy chọn, yêu cầu https://)'
                    : 'Mã xác thực (tùy chọn, yêu cầu https://)'}
                  <TextInput
                    type="password"
                    autoComplete="off"
                    placeholder={smartPlug.hasPassword ? 'Đã lưu bảo mật (nhập mới để thay thế)' : undefined}
                    {...plugField('password')}
                  />
                </label>
                {smartPlug.hasPassword && (
                  <Button
                    variant="secondary"
                    size="md"
                    disabled={plugTesting}
                    onClick={() => updateSmartPlug({ username: '', password: '' })}
                  >
                    Xóa mật khẩu đã lưu
                  </Button>
                )}
                <Button variant="secondary" size="md" leadingIcon="sync" disabled={plugTesting || !smartPlug.host.trim() || plugInsecureWithCreds} onClick={handleTestSmartPlug}>
                  {plugTesting ? 'Đang kiểm tra…' : 'Kiểm tra kết nối'}
                </Button>
              </div>
              {!smartPlug.host.trim() && smartPlug.enabled && <p role="status" className={hint}>Nhập địa chỉ ổ cắm để bắt đầu đo.</p>}
            </fieldset>
          </Collapsible>
          {plugTestMsg && (
            <div role="status" className={`text-[12px] [overflow-wrap:anywhere] ${plugTestMsg.ok ? 'text-[var(--accent-cost)]' : 'text-[var(--accent-danger)]'}`}>
              {plugTestMsg.text}
            </div>
          )}
        </SurfaceCard>

        <SurfaceCard padding="md" className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className={heading}>Điện tiêu thụ khi máy ngủ (Sleep / Standby)</h2>
              <p className={hint}>
                Tự động phân biệt S3 Sleep, Modern Standby (S0ix) và bỏ qua Hibernate (S4 = 0 W). Với laptop ngủ bằng pin, không tính trùng điện sạc lại.
              </p>
            </div>
            <Switch
              label="Tính điện khi ngủ"
              checked={sleepTracking.enabled}
              onChange={(enabled) => updateSleepTracking({ enabled })}
            />
          </div>

          <Collapsible open={sleepTracking.enabled}>
            <div className="space-y-3 border-t border-[var(--border-hairline)] pt-4">
              <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
                <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  <span>Công suất ngủ của máy (W)</span>
                  <TextInput
                    type="number"
                    min={0.3}
                    max={25}
                    step={0.1}
                    placeholder={
                      sleepTracking.calibratedPcSleepWatts != null
                        ? `Tự hiệu chuẩn (${sleepTracking.calibratedPcSleepWatts} W)`
                        : 'Tự động (3.5 W S3 / 6.5 W S0ix)'
                    }
                    value={
                      sleepWattsDraft !== null
                        ? sleepWattsDraft
                        : sleepTracking.customPcSleepWatts != null
                          ? String(sleepTracking.customPcSleepWatts)
                          : ''
                    }
                    onChange={(e) => setSleepWattsDraft(e.target.value)}
                    onBlur={() => {
                      if (sleepWattsDraft === null) return;
                      const raw = sleepWattsDraft.trim();
                      setSleepWattsDraft(null);
                      if (!raw) {
                        updateSleepTracking({ customPcSleepWatts: null });
                        return;
                      }
                      const num = Number(raw);
                      if (Number.isFinite(num) && num >= 0.3 && num <= 25) {
                        updateSleepTracking({ customPcSleepWatts: Math.round(num * 10) / 10 });
                      }
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') e.currentTarget.blur();
                      if (e.key === 'Escape') setSleepWattsDraft(null);
                    }}
                  />
                </label>

                <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  <span>Màn hình rời ở chế độ chờ (W/màn)</span>
                  <TextInput
                    type="number"
                    min={0}
                    max={3}
                    step={0.1}
                    value={
                      monStandbyDraft !== null
                        ? monStandbyDraft
                        : String(sleepTracking.externalMonitorStandbyWatts ?? 0.5)
                    }
                    onChange={(e) => setMonStandbyDraft(e.target.value)}
                    onBlur={() => {
                      if (monStandbyDraft === null) return;
                      const num = Number(monStandbyDraft.trim());
                      setMonStandbyDraft(null);
                      if (Number.isFinite(num) && num >= 0 && num <= 3) {
                        updateSleepTracking({ externalMonitorStandbyWatts: Math.round(num * 10) / 10 });
                      }
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') e.currentTarget.blur();
                      if (e.key === 'Escape') setMonStandbyDraft(null);
                    }}
                  />
                </label>

                <label className="flex min-w-0 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
                  <span>Thiết bị khác trên cùng ổ cắm (W)</span>
                  <TextInput
                    type="number"
                    min={0}
                    max={500}
                    step={0.5}
                    value={
                      otherStripDraft !== null
                        ? otherStripDraft
                        : String(sleepTracking.otherStripWatts ?? 0)
                    }
                    onChange={(e) => setOtherStripDraft(e.target.value)}
                    onBlur={() => {
                      if (otherStripDraft === null) return;
                      const num = Number(otherStripDraft.trim());
                      setOtherStripDraft(null);
                      if (Number.isFinite(num) && num >= 0 && num <= 500) {
                        updateSleepTracking({ otherStripWatts: Math.round(num * 10) / 10 });
                      }
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') e.currentTarget.blur();
                      if (e.key === 'Escape') setOtherStripDraft(null);
                    }}
                  />
                </label>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className={hint}>
                  {sleepTracking.customPcSleepWatts != null
                    ? `Đang dùng mức thủ công ${sleepTracking.customPcSleepWatts} W cho thân máy.`
                    : sleepTracking.calibratedPcSleepWatts != null
                      ? `Đã tự hiệu chuẩn từ ổ cắm thông minh: ${sleepTracking.calibratedPcSleepWatts} W.`
                      : 'Để trống để WattPulse tự nhận diện mức chờ theo Desktop/Laptop và tự hiệu chuẩn nếu có ổ cắm thông minh.'}
                </p>
                {sleepTracking.customPcSleepWatts != null && (
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => updateSleepTracking({ customPcSleepWatts: null })}
                  >
                    Dùng mức tự động
                  </Button>
                )}
              </div>
            </div>
          </Collapsible>
        </SurfaceCard>
      </div>
      )}

      {section === 'system' && (
      <SurfaceCard padding="md" className="space-y-4">
        <h2 className={heading}>Giao diện và hệ thống</h2>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">Chủ đề hiển thị</span>
          <SegmentedControl id="theme-toggle" size="sm" value={settings.theme}
            onChange={(theme) => onUpdateSettings({ theme })}
            options={[
              { value: 'dark', label: 'Tối', icon: 'theme.dark' },
              { value: 'light', label: 'Sáng', icon: 'theme.light' },
            ]} />
        </div>
        <div className="space-y-2 border-t border-[var(--border-hairline)] pt-4">
          <Switch label="Khởi động cùng Windows" checked={settings.launchAtStartup}
            onChange={(launchAtStartup) => onUpdateSettings({ launchAtStartup })} />
          <p className={hint}>WattPulse chạy gọn dưới khay hệ thống và chỉ hiện HUD nếu bạn đã bật.</p>
        </div>
      </SurfaceCard>
      )}

      {section === 'data' && (
      <div className="space-y-4">
        <SurfaceCard padding="md" className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className={heading}>Lịch sử nhập từ Windows</h2>
              <p className={hint}>
                Đồng bộ nhanh lấy lịch bật, tắt máy 30 ngày từ nhật ký Windows. Đồng bộ SRUM bổ sung lịch sử ứng dụng (cần quyền quản trị viên).
              </p>
            </div>
            {history.taskManagerSync && (
              <span className="font-mono-num text-[12px] text-[var(--text-secondary)]">
                {history.taskManagerSync.daysImported} ngày · {history.taskManagerSync.sessionsImported} phiên
              </span>
            )}
          </div>
          <div className="flex flex-wrap gap-2.5">
            <Button variant="secondary" size="sm" leadingIcon="sync" disabled={syncBusy !== null || dataBusy !== null} onClick={() => runSync('quick')}>
              {syncBusy === 'quick' ? 'Đang đồng bộ…' : 'Đồng bộ nhanh'}
            </Button>
            <Button variant="secondary" size="sm" leadingIcon="shield" disabled={syncBusy !== null || dataBusy !== null} onClick={() => runSync('srum')}>
              {syncBusy === 'srum' ? 'Đang đồng bộ SRUM…' : 'Đồng bộ SRUM'}
            </Button>
          </div>
          {!syncBusy && (syncMsg || history.taskManagerSync?.message) && (
            <p role="status" className={`${hint} select-text [overflow-wrap:anywhere]`}>{syncMsg || history.taskManagerSync?.message}</p>
          )}
        </SurfaceCard>

        <SurfaceCard padding="md" className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className={heading}>Dữ liệu đo của WattPulse</h2>
              <p className={hint}>Xuất toàn bộ lịch sử tiêu thụ theo ngày ra tệp CSV để lưu trữ hoặc phân tích ngoài.</p>
            </div>
            <Button variant="secondary" size="sm" leadingIcon="download" disabled={syncBusy !== null || dataBusy !== null} onClick={handleExport}>
              {dataBusy === 'export' ? 'Đang xuất…' : 'Xuất CSV'}
            </Button>
          </div>
          {dataMsg && <div role="status" className={`${hint} select-text [overflow-wrap:anywhere]`}>{dataMsg}</div>}
        </SurfaceCard>

        <SurfaceCard padding="md" className="border-[var(--accent-danger)]/35 space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h2 className="text-[15px] font-semibold text-[var(--accent-danger)]">Xóa lịch sử đo</h2>
              <p className={hint}>
                Thao tác này xóa vĩnh viễn lịch sử đo của WattPulse, lịch sử đã nhập từ Windows và kết quả đối chuẩn. Cài đặt hiện tại được giữ nguyên.
              </p>
            </div>
            <Button variant="danger" size="sm" leadingIcon="trash" disabled={syncBusy !== null || dataBusy !== null} onClick={() => setResetOpen(true)}>
              Xóa toàn bộ lịch sử
            </Button>
          </div>
        </SurfaceCard>
      </div>
      )}

      {section === 'account' && (
      <SurfaceCard padding="md" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <UiIcon
              name={isEnterpriseEmployee ? 'enterprise.building' : 'enterprise.desktop'}
              size={20}
              className={isEnterpriseEmployee ? 'text-[var(--accent-cost)]' : 'text-[var(--accent-energy)]'}
            />
            <div className="min-w-0">
              <h2 className={heading}>
                {isEnterpriseEmployee
                  ? `Doanh nghiệp · ${enterprise?.orgName || 'Enterprise'}`
                  : 'Máy cá nhân (lưu cục bộ)'}
              </h2>
              <p className={hint}>
                {isEnterpriseEmployee
                  ? `Thiết bị: ${enterprise?.deviceName || 'Workstation'} · Phòng ban: ${enterprise?.department || 'Chung'} · Máy chủ: ${enterprise?.serverUrl}`
                  : 'Dữ liệu điện năng lưu trực tiếp trên máy này, không cần tài khoản hay máy chủ.'}
              </p>
            </div>
          </div>

          {isEnterpriseEmployee ? (
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                icon="sync"
                loading={entSyncBusy}
                onClick={handleEnterpriseSync}
              >
                Đồng bộ ngay
              </Button>
              <Button
                variant="danger"
                size="sm"
                icon="enterprise.lock"
                onClick={() => setUnenrollOpen(true)}
              >
                Rời Doanh nghiệp (Yêu cầu Admin)
              </Button>
              {onLocalEnterpriseOptOut && (
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={entSyncBusy}
                  onClick={handleLocalEnterpriseOptOut}
                >
                  Ngừng đồng bộ & xóa cấu hình cục bộ
                </Button>
              )}
            </div>
          ) : (
            onOpenModeSelector && (
              <Button
                variant="secondary"
                size="sm"
                icon="enterprise.building"
                onClick={() => onOpenModeSelector()}
              >
                Chuyển chế độ / Enterprise
              </Button>
            )
          )}
        </div>

        {isEnterpriseEmployee && (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3 pt-1">
            <div className="rounded-xl bg-[var(--bg-subtle)] p-3.5 space-y-1.5 text-[12px]">
              <div className="font-semibold text-[var(--text-primary)]">Chính sách của tổ chức</div>
              <div className="text-[var(--text-secondary)]">
                Đồng bộ gần nhất:{' '}
                <strong className="font-mono-num text-[var(--text-primary)]">
                  {enterprise?.lastSyncTs
                    ? new Date(enterprise.lastSyncTs).toLocaleTimeString('vi-VN')
                    : 'Đang chờ nhịp đầu tiên'}
                </strong>
              </div>
              <div className="text-[var(--text-secondary)]">
                Mức chính sách: <strong className="text-[var(--text-primary)]">{privacyInfo.shortLabel}</strong>
              </div>
              <div className="text-[var(--text-secondary)]">
                Khóa biểu giá điện: <strong className="text-[var(--text-primary)]">{tariffLocked ? 'Do công ty quản lý' : 'Cho phép tùy chỉnh'}</strong>
              </div>
              {enterprise?.lastSyncError && (
                <div className="text-[var(--accent-danger)]">{enterprise.lastSyncError}</div>
              )}
              {enterpriseInsecureHttp && (
                <div className="text-[var(--accent-warn)]">
                  Máy chủ Enterprise đang dùng <code>http://</code> cũ nên đồng bộ đã tạm chặn. Hãy cấu hình lại <code>https://</code> hoặc chọn Ngừng đồng bộ &amp; xóa cấu hình cục bộ.
                </div>
              )}
              <div className="text-[var(--text-secondary)]">
                Nếu bạn ngừng đồng bộ cục bộ, mọi lượt đồng bộ mới sẽ bị chặn ngay lập tức và lịch sử đo trên máy vẫn được giữ nguyên (nếu có một yêu cầu đã kịp gửi lên mạng ngay trước lúc bấm ngừng, phản hồi trả về sẽ bị hủy và không khôi phục kết nối); bản ghi thiết bị đã gửi trước đó trên máy chủ tổ chức vẫn tồn tại cho tới khi quản trị viên gỡ phía server.
              </div>
            </div>

            <div className="rounded-xl bg-[var(--bg-subtle)] p-3.5 space-y-1.5 text-[12px]">
              <div className="font-semibold text-[var(--text-primary)]">Dữ liệu máy này đang gửi</div>
              <ul className="list-disc pl-4 space-y-0.5 text-[var(--text-secondary)]">
                {ENTERPRISE_SYNCED_FIELDS.map((field) => (
                  <li key={field}>{field}</li>
                ))}
              </ul>
              <p className="pt-1 text-[11.5px] text-[var(--text-tertiary)]">{ENTERPRISE_NOT_SYNCED_SUMMARY}</p>
            </div>
          </div>
        )}
        {entSyncMsg && <p role="status" className={hint}>{entSyncMsg}</p>}
      </SurfaceCard>
      )}
      </PageTransition>

      <Modal
        open={resetOpen}
        onClose={() => setResetOpen(false)}
        preventClose={dataBusy === 'reset'}
        title="Xóa toàn bộ lịch sử đo?"
        description="Toàn bộ lịch sử đo của WattPulse, lịch sử đã nhập từ Windows và kết quả đối chuẩn sẽ bị xóa vĩnh viễn. Các cài đặt của bạn vẫn được giữ nguyên."
        footer={
          <>
            <Button
              data-modal-initial-focus=""
              variant="secondary"
              size="md"
              disabled={dataBusy === 'reset'}
              onClick={() => setResetOpen(false)}
            >
              Hủy
            </Button>
            <Button variant="dangerSolid" size="md" disabled={dataBusy === 'reset'} onClick={handleReset}>
              {dataBusy === 'reset' ? 'Đang xóa…' : 'Xác nhận xóa'}
            </Button>
          </>
        }
      />

      {isEnterpriseEmployee && onUnenrollEnterprise && (
        <EnterpriseUnenrollModal
          open={unenrollOpen}
          orgName={enterprise?.orgName || 'Doanh nghiệp'}
          deviceName={enterprise?.deviceName || 'Workstation'}
          onClose={() => setUnenrollOpen(false)}
          onConfirmUnenroll={onUnenrollEnterprise}
        />
      )}
    </div>
  );
}
