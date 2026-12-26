import { useState } from 'react';
import type {
  AppSettings,
  HistoryPayload,
  SmartPlugProvider,
  SmartPlugSettings,
  TariffMode,
} from '../types/telemetry';
import { EVN_5_TIER_2026, EVN_6_TIER_LEGACY, getCurrentBillingCycle } from '../lib/tariff';
import { DEFAULT_SMART_PLUG_SETTINGS } from '../lib/powerModes';
import { formatVnd } from '../lib/format';
import { SelectDropdown } from '../components/SelectDropdown';
import {
  Button,
  ChoiceChip,
  Modal,
  SegmentedControl,
  Switch,
  TextInput,
} from '../ui';

interface SettingsViewProps {
  settings: AppSettings;
  history: HistoryPayload;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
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

function FixedPrice({ value, onChange }: { value: number; onChange: (value: number) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const candidate = Number(draft ?? value);
  const invalid = !Number.isInteger(candidate) || candidate < 500 || candidate > 20000;
  const commit = () => {
    if (draft === null || invalid) return;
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
            active={candidate === v}
            onClick={() => {
              setDraft(null);
              onChange(v);
            }}
          >
            {formatVnd(v)}
          </ChoiceChip>
        ))}
      </div>
      <p id="rate-hint" role="status" className={invalid ? 'text-[12px] text-[var(--accent-danger)]' : hint}>
        {invalid
          ? `Nhập số nguyên từ 500 đến 20.000 ₫. Đơn giá đang áp dụng là ${formatVnd(value)}/kWh.`
          : 'Nhấn Enter hoặc rời ô nhập để lưu. Nhấn Esc để hủy.'}
      </p>
    </div>
  );
}

export function SettingsView({ settings, history, onUpdateSettings }: SettingsViewProps) {
  const [resetOpen, setResetOpen] = useState(false);
  const [dataBusy, setDataBusy] = useState<'export' | 'reset' | null>(null);
  const [dataMsg, setDataMsg] = useState('');
  const [syncBusy, setSyncBusy] = useState<'quick' | 'srum' | null>(null);
  const [syncMsg, setSyncMsg] = useState('');
  const [hudMsg, setHudMsg] = useState('');
  const [plugDraft, setPlugDraft] = useState<Partial<SmartPlugSettings> | null>(null);
  const [plugTesting, setPlugTesting] = useState(false);
  const [plugTestMsg, setPlugTestMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const smartPlug = { ...(settings.smartPlug ?? DEFAULT_SMART_PLUG_SETTINGS), ...plugDraft };

  // Avoid writing a partial address or token to the running poller on every keypress.
  const updateSmartPlug = (patch: Partial<SmartPlugSettings>) => {
    setPlugTestMsg(null);
    onUpdateSettings({ smartPlug: { ...smartPlug, ...patch } });
    setPlugDraft(null);
  };
  const plugField = (key: 'host' | 'username' | 'password' | 'jsonPowerPath') => ({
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

  const activeTiers = settings.tariffMode === 'evn-6-tier' ? EVN_6_TIER_LEGACY : EVN_5_TIER_2026;
  const vatMult = 1 + settings.vatPercent / 100;
  const cycle = getCurrentBillingCycle(new Date(), settings.billingStartDay);
  const hasTiers = settings.tariffMode !== 'fixed';
  const genericPlug = smartPlug.provider === 'generic-http';

  return (
    <div className="space-y-5 pb-6 text-[13px]">
      <h1 className="text-[24px] font-semibold tracking-tight">Giá điện & cài đặt</h1>

      <section className="ios-card space-y-4 p-5">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <h2 className={heading}>Biểu giá điện</h2>
          <span className={hint}>Kỳ hiện tại {cycle.rangeLabel} · {cycle.daysInCycle} ngày</span>
        </div>
        <SegmentedControl<TariffMode> id="tariff-mode" value={settings.tariffMode}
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
                        active={settings.vatPercent === v}
                        onClick={() => onUpdateSettings({ vatPercent: v })}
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
            <FixedPrice value={settings.fixedRateVnd} onChange={(fixedRateVnd) => onUpdateSettings({ fixedRateVnd })} />
          )}
        </div>
      </section>

      <section className="ios-card space-y-4 p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className={heading}>Bảng nổi (HUD)</h2>
          <Button variant="secondary" size="sm" leadingIcon="snap" onClick={snapHud}>
            Đưa về góc trên bên phải
          </Button>
        </div>
        <div className="grid grid-cols-1 gap-x-7 gap-y-3 md:grid-cols-3">
          <Switch label="Hiển thị HUD" checked={settings.hudVisible} onChange={(hudVisible) => onUpdateSettings({ hudVisible })} />
          <Switch label="Hiển thị chi tiết" checked={settings.hudExpanded} onChange={(hudExpanded) => onUpdateSettings({ hudExpanded })} />
          <Switch label="Cho phép nhấp xuyên" checked={settings.hudClickThrough} onChange={(hudClickThrough) => onUpdateSettings({ hudClickThrough })} />
        </div>
        <p className={hint}>
          <strong>Ctrl + Shift + W</strong> để ẩn hoặc hiện HUD. {settings.hudClickThrough ? 'Giữ Alt và nhấp' : 'Nhấp'} để kéo hoặc cuộn chỉnh độ rộng. Nhấp lần nữa để mở WattPulse.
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
      </section>

      <div className="grid grid-cols-1 gap-5 md:grid-cols-2">
        <section className="ios-card space-y-4 p-5">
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
        </section>

        <section className="ios-card space-y-4 p-5">
          <h2 className={heading}>Giao diện và hệ thống</h2>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="font-medium">Chủ đề</span>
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
            <p className={hint}>WattPulse chạy dưới khay hệ thống và chỉ hiện HUD nếu bạn đã bật.</p>
          </div>
        </section>
      </div>

      <section className="ios-card space-y-4 p-5">
        <div className="flex items-center justify-between gap-3">
          <h2 className={heading}>Ổ cắm thông minh</h2>
          <div className="w-44">
            <Switch label="Đo qua mạng LAN" checked={smartPlug.enabled}
              onChange={(enabled) => updateSmartPlug({ enabled })} />
          </div>
        </div>
        <p className={hint}>
          Khi có kết nối, WattPulse dùng công suất đo tại ổ cắm. Bạn có thể kiểm tra kết nối trước khi bật.
        </p>
        <fieldset disabled={plugTesting} className="min-w-0 space-y-3">
          <legend className="sr-only">Cấu hình ổ cắm</legend>
          <SegmentedControl<SmartPlugProvider> id="smart-plug-provider" size="sm" fullWidth value={smartPlug.provider}
            onChange={(provider) => {
              if (provider === smartPlug.provider) return;
              const path = smartPlug.jsonPowerPath?.trim();
              // Built-in providers parse their own schemas. Keep custom paths across switches.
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
          <div className="flex flex-wrap items-end justify-between gap-3">
            <label className="flex min-w-0 flex-1 flex-col gap-1.5 text-[12px] text-[var(--text-secondary)]">
              {genericPlug ? 'Bearer token của Home Assistant (tùy chọn)' : 'Mã xác thực (tùy chọn)'}
              <TextInput type="password" autoComplete="off" {...plugField('password')} />
            </label>
            <Button variant="secondary" size="md" leadingIcon="sync" disabled={plugTesting || !smartPlug.host.trim()} onClick={handleTestSmartPlug}>
              {plugTesting ? 'Đang kiểm tra…' : 'Kiểm tra kết nối'}
            </Button>
          </div>
          {!smartPlug.host.trim() && smartPlug.enabled && <p role="status" className={hint}>Nhập địa chỉ ổ cắm để bắt đầu đo.</p>}
        </fieldset>
        {plugTestMsg && (
          <div role="status" className={`text-[12px] [overflow-wrap:anywhere] ${plugTestMsg.ok ? 'text-[var(--accent-cost)]' : 'text-[var(--accent-danger)]'}`}>
            {plugTestMsg.text}
          </div>
        )}
      </section>

      <section className="ios-card space-y-4 p-5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className={heading}>Lịch sử Windows</h2>
          {history.taskManagerSync && (
            <span className={hint}>{history.taskManagerSync.daysImported} ngày · {history.taskManagerSync.sessionsImported} phiên</span>
          )}
        </div>
        <p className={hint}>
          Đồng bộ nhanh lấy lịch bật, tắt máy trong 30 ngày và thời gian CPU từ Task Manager. Đồng bộ SRUM bổ sung lịch sử ứng dụng và cần quyền quản trị viên.
        </p>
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

        <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--border-hairline)] pt-4">
          <h3 className="font-semibold">Lịch sử đo của WattPulse</h3>
          <div className="flex flex-wrap gap-2">
            <Button variant="secondary" size="sm" leadingIcon="download" disabled={syncBusy !== null || dataBusy !== null} onClick={handleExport}>
              {dataBusy === 'export' ? 'Đang xuất…' : 'Xuất CSV'}
            </Button>
            <Button variant="danger" size="sm" leadingIcon="trash" disabled={syncBusy !== null || dataBusy !== null} onClick={() => setResetOpen(true)}>
              Xóa lịch sử
            </Button>
          </div>
        </div>
        {dataMsg && <div role="status" className={`${hint} select-text [overflow-wrap:anywhere]`}>{dataMsg}</div>}
      </section>

      <Modal
        open={resetOpen}
        onClose={() => setResetOpen(false)}
        preventClose={dataBusy === 'reset'}
        title="Xóa toàn bộ lịch sử đo?"
        description="Dữ liệu đo, lịch sử đã nhập và kết quả hiệu chuẩn sẽ bị xóa vĩnh viễn. Các cài đặt của bạn vẫn được giữ nguyên."
        footer={
          <>
            <Button variant="secondary" size="md" disabled={dataBusy === 'reset'} onClick={() => setResetOpen(false)}>
              Hủy
            </Button>
            <Button variant="dangerSolid" size="md" disabled={dataBusy === 'reset'} onClick={handleReset}>
              {dataBusy === 'reset' ? 'Đang xóa…' : 'Xác nhận xóa'}
            </Button>
          </>
        }
      />
    </div>
  );
}
