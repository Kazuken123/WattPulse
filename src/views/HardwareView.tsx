import { useMemo, useRef, useState } from 'react';
import type {
  AppSettings,
  ComponentCategory,
  CustomAccessory,
  HistoryPayload,
  LiveSnapshot,
} from '../types/telemetry';
import { SelectDropdown } from '../components/SelectDropdown';
import { AnimatedNumber } from '../components/AnimatedNumber';
import { TemperatureChart } from '../components/TemperatureChart';
import { formatDurationVi, formatKwh, formatVnd, formatWatts } from '../lib/format';
import { getMarginalRateVndPerKwh } from '../lib/tariff';
import {
  computeHardwarePeriodBreakdown,
  type HardwarePeriodScope,
} from '../lib/hardwareBreakdown';
import {
  Button,
  Collapsible,
  getHardwareIconName,
  IconBadge,
  ProgressBar,
  SegmentedControl,
  SurfaceCard,
  Switch,
  TextInput,
  UiIcon,
} from '../ui';

interface HardwareViewProps {
  snapshot: LiveSnapshot | null;
  history?: HistoryPayload;
  settings: AppSettings;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
}

type FilterCat = 'all' | ComponentCategory;

const categories = [
  { value: 'compute', label: 'CPU và GPU' },
  { value: 'display', label: 'Màn hình' },
  { value: 'peripheral', label: 'Ngoại vi' },
  { value: 'system', label: 'Hệ thống và PSU' },
] as const;

const sourceMeta = {
  sensor: { label: 'Cảm biến', badgeClass: 'bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]' },
  'usb-spec': { label: 'Thông số USB', badgeClass: 'bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]' },
  custom: { label: 'Tùy chỉnh', badgeClass: 'bg-[var(--accent-warn-soft)] text-[var(--accent-warn)]' },
  mixed: { label: 'Cảm biến + ước tính', badgeClass: 'bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]' },
  estimated: { label: 'Ước tính', badgeClass: 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]' },
} as const;

const statusLabels = {
  active: 'Hoạt động',
  idle: 'Nhàn rỗi',
  standby: 'Chờ',
  disconnected: 'Mất kết nối',
};

function PowerBreakdown({ snapshot, settings }: Pick<HardwareViewProps, 'snapshot' | 'settings'>) {
  const rate = getMarginalRateVndPerKwh(snapshot?.monthKwh ?? 0, settings);
  const plug = snapshot?.smartPlug;
  const metered = Boolean(plug?.enabled && plug.connected && plug.wallWatts != null && plug.wallWatts > 5);
  const battery = snapshot?.battery?.present ? snapshot.battery : null;
  const groups = categories.map((cat) => ({
    ...cat,
    watts: snapshot?.categoryWatts[cat.value] ?? 0,
  }));
  // A smart plug can measure less than the sum of the modeled components.
  const total = groups.reduce((sum, cat) => sum + cat.watts, 0);

  if (!snapshot) {
    return (
      <SurfaceCard padding="md" className="py-10 text-center text-[13px] text-[var(--text-secondary)]">
        <div role="status">Đang chờ dữ liệu công suất…</div>
      </SurfaceCard>
    );
  }

  const batteryPowerLabel = battery
    ? battery.charging && battery.chargeWatts != null && battery.chargeWatts > 0.1
      ? `+${formatWatts(battery.chargeWatts, 1)}`
      : !battery.acOnline && battery.dischargeWatts != null && battery.dischargeWatts > 0.1
        ? `-${formatWatts(battery.dischargeWatts, 1)}`
        : battery.systemInputWatts != null && battery.systemInputWatts > 0.1
          ? formatWatts(battery.systemInputWatts, 1)
          : '—'
    : '—';

  const batteryStateText = battery
    ? battery.charging
      ? 'Đang sạc'
      : battery.acOnline
        ? 'Cắm sạc (AC)'
        : 'Đang dùng pin'
    : '';

  return (
    <SurfaceCard padding="none" className="px-5 py-4">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <h2 className="truncate text-[12px] font-medium text-[var(--text-secondary)]">
              {metered
                ? `Đo tại ổ cắm · ${plug?.providerLabel}`
                : battery
                  ? 'Công suất hệ thống (Laptop)'
                  : 'Công suất ước tính tại ổ cắm'}
            </h2>
            <span
              className={`inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-semibold ${
                metered
                  ? 'bg-[var(--accent-cost-soft)] text-[var(--accent-cost)]'
                  : 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]'
              }`}
            >
              {metered ? 'Ổ cắm thông minh' : 'Mô hình linh kiện'}
            </span>
          </div>
          <div className="flex items-baseline gap-3 mt-1">
            <AnimatedNumber
              value={snapshot.wallWatts}
              formatter={(v) => formatWatts(v)}
              className="text-[30px] font-semibold tracking-tight"
            />
            <span className="font-mono-num text-[12px] font-medium text-[var(--accent-cost)]">
              ≈ {formatVnd((snapshot.wallWatts / 1000) * rate)}/giờ
            </span>
          </div>
        </div>
        {battery ? (
          <dl className="flex flex-wrap shrink-0 gap-5 text-[12px] text-[var(--text-secondary)]">
            <div>
              <dt>Nguồn & pin</dt>
              <dd className="font-mono-num text-[14.5px] font-semibold text-[var(--text-primary)] mt-1">
                {batteryStateText}
                {battery.percent != null ? ` · ${Math.round(battery.percent)}%` : ''}
              </dd>
            </div>
            <div>
              <dt>{battery.charging ? 'Công suất sạc' : !battery.acOnline ? 'Công suất xả' : 'Nguồn vào'}</dt>
              <dd className="font-mono-num text-[14.5px] font-semibold text-[var(--text-primary)] mt-1">
                {batteryPowerLabel}
              </dd>
            </div>
            <div>
              <dt>Nội bộ máy (DC)</dt>
              <dd className="font-mono-num text-[14.5px] font-semibold text-[var(--text-primary)] mt-1">
                {snapshot.dcInternalWatts > 0 ? formatWatts(snapshot.dcInternalWatts) : '—'}
              </dd>
            </div>
          </dl>
        ) : (
          <dl className="flex flex-wrap shrink-0 gap-6 text-[12px] text-[var(--text-secondary)]">
            <div>
              <dt>Nội bộ PC (DC)</dt>
              <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">
                {snapshot.dcInternalWatts > 0 ? formatWatts(snapshot.dcInternalWatts) : '—'}
              </dd>
            </div>
            <div>
              <dt>Hao hụt PSU</dt>
              <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">
                {snapshot.psuLossWatts >= 0 ? formatWatts(snapshot.psuLossWatts) : '—'}
              </dd>
            </div>
            <div>
              <dt>Hiệu suất PSU</dt>
              <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">
                {snapshot.psuEfficiency > 0 ? `${Math.round(snapshot.psuEfficiency * 100)}%` : '—'}
              </dd>
            </div>
          </dl>
        )}
      </div>

      <div aria-hidden="true" className="mt-4 h-2 w-full rounded-full bg-[var(--bg-subtle)] overflow-hidden flex">
        {groups.map(({ value, watts }) => (
          <div
            key={value}
            style={{
              width: total > 0 ? `${(watts / total) * 100}%` : 0,
              background: `var(--bar-${value})`,
              transition: 'width 260ms ease-out',
            }}
          />
        ))}
      </div>
      <dl aria-label="Phân bổ công suất theo nhóm" className="mt-3 flex flex-wrap justify-between gap-2 text-[12px]">
        {groups.map(({ value, label, watts }) => (
          <div key={value} className="flex items-center gap-1.5">
            <dt className="flex items-center gap-1.5 text-[var(--text-secondary)]">
              <span className="w-2 h-2 rounded-sm" style={{ background: `var(--bar-${value})` }} />{label}
            </dt>
            <dd className="font-mono-num">{formatWatts(watts)}</dd>
          </div>
        ))}
      </dl>
      <p className="mt-2.5 pt-2 border-t border-[var(--border-hairline)] text-[11.5px] text-[var(--text-tertiary)]">
        {metered
          ? `Tỷ trọng từng thiết bị tính trên tổng mô hình linh kiện (${formatWatts(total)}). Công suất đo tại ổ cắm LAN (${formatWatts(snapshot.wallWatts)}) có thể chênh lệch do thiết bị phụ hoặc sai số ước tính.`
          : `Tỷ trọng phần trăm ở bảng bên dưới tính trên tổng công suất linh kiện và ngoại vi (${formatWatts(total)}).`}
      </p>
    </SurfaceCard>
  );
}

function HardwareEnergyBreakdownCard({
  snapshot,
  history,
  settings,
  activeFilter,
  onSelectCategory,
}: {
  snapshot: LiveSnapshot | null;
  history?: HistoryPayload;
  settings: AppSettings;
  activeFilter: FilterCat;
  onSelectCategory: (cat: ComponentCategory) => void;
}) {
  const [scope, setScope] = useState<HardwarePeriodScope>('today');
  const [showSystemDetails, setShowSystemDetails] = useState(true);

  const breakdown = useMemo(
    () =>
      computeHardwarePeriodBreakdown({
        history,
        snapshot,
        settings,
        scope,
      }),
    [history, snapshot, settings, scope]
  );

  if (breakdown.totalKwh <= 0.0001 && !snapshot) return null;

  return (
    <SurfaceCard padding="none" className="px-5 py-4 space-y-3.5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-[14px] font-semibold tracking-tight text-[var(--text-primary)]">
            Điện năng tích lũy theo phần cứng · {breakdown.periodLabel}
          </h2>
          <p className="mt-0.5 text-[11.5px] text-[var(--text-secondary)] font-mono-num">
            Tổng{' '}
            <strong className="text-[var(--text-primary)]">
              {formatKwh(breakdown.totalKwh)}
            </strong>{' '}
            ·{' '}
            <strong className="text-[var(--accent-cost)]">
              {formatVnd(breakdown.totalCostVnd)}
            </strong>
            {breakdown.activeSec > 0 && ` · Bật ${formatDurationVi(breakdown.activeSec)}`}
            {breakdown.sleepSec >= 60 && ` · Ngủ ${formatDurationVi(breakdown.sleepSec)}`}
          </p>
        </div>

        <SegmentedControl<HardwarePeriodScope>
          id="hw-energy-scope"
          size="sm"
          value={scope}
          onChange={setScope}
          options={[
            { value: 'today', label: 'Hôm nay' },
            { value: 'month', label: settings.billingStartDay > 1 ? 'Kỳ này' : 'Tháng này' },
          ]}
        />
      </div>

      {/* Stacked proportion bar for cumulative kWh across all 4 hardware groups */}
      <div
        aria-hidden="true"
        className="h-2 w-full rounded-full bg-[var(--bg-subtle)] overflow-hidden flex"
      >
        {breakdown.rows.map((row) => (
          <div
            key={row.category}
            style={{
              width: `${row.sharePct}%`,
              background: `var(--bar-${row.category})`,
              transition: 'width 260ms ease-out',
            }}
          />
        ))}
      </div>

      {/* 4 Reconciled Hardware Group Rows */}
      <div className="divide-y divide-[var(--border-hairline)]">
        {breakdown.rows.map((row) => {
          const src = sourceMeta[row.sourceKind] ?? sourceMeta.estimated;
          const isSelected = activeFilter === row.category;
          const isCompute = row.category === 'compute';
          const isSystem = row.category === 'system';

          return (
            <div key={row.category} className="py-2.5 first:pt-1 last:pb-1">
              <div className="flex flex-wrap items-center justify-between gap-2.5">
                <button
                  type="button"
                  onClick={() => onSelectCategory(row.category)}
                  className="flex flex-1 min-w-[200px] items-center gap-2.5 text-left rounded-lg px-1.5 py-1 -mx-1.5 hover:bg-[var(--bg-hover)] transition-colors cursor-pointer"
                  title={`Lọc bảng linh kiện bên dưới theo nhóm ${row.label}`}
                >
                  <span
                    className="h-2.5 w-2.5 rounded-sm shrink-0"
                    style={{ background: `var(--bar-${row.category})` }}
                  />
                  <span
                    className={`text-[13px] font-semibold truncate ${
                      isSelected ? 'text-[var(--accent-energy)]' : 'text-[var(--text-primary)]'
                    }`}
                  >
                    {row.label}
                  </span>
                  <span
                    className={`inline-flex items-center rounded-full px-2 py-0.5 text-[10px] font-semibold shrink-0 ${src.badgeClass}`}
                  >
                    {row.sourceLabel}
                  </span>
                  {row.liveWatts > 0 && (
                    <span className="hidden sm:inline font-mono-num text-[11px] text-[var(--text-tertiary)] shrink-0">
                      Hiện tại {formatWatts(row.liveWatts)}
                    </span>
                  )}
                </button>

                <div className="flex items-center gap-3 font-mono-num text-right shrink-0">
                  <span className="text-[11.5px] text-[var(--text-secondary)] w-9">
                    {row.displaySharePct}%
                  </span>
                  <span className="text-[13px] font-semibold text-[var(--text-primary)] min-w-[82px]">
                    {formatKwh(row.kwh, true)}
                  </span>
                  <span className="text-[12.5px] font-medium text-[var(--accent-cost)] min-w-[68px]">
                    {formatVnd(row.displayCostVnd)}
                  </span>
                </div>
              </div>

              {/* CPU & GPU: show dynamic apps vs static silicon idle split (reconciles directly with Apps tab!) */}
              {isCompute && breakdown.computeTotalKwh > 0.0001 && (
                <div className="mt-1.5 ml-5 pl-3 border-l-2 border-[var(--border-hairline)] flex flex-wrap items-center justify-between gap-x-4 gap-y-1 text-[11.5px] text-[var(--text-secondary)] font-mono-num">
                  <span>
                    Tải động ứng dụng:{' '}
                    <strong className="text-[var(--text-primary)]">
                      {formatKwh(breakdown.appsDynamicKwh, true)}
                    </strong>{' '}
                    ({formatVnd(breakdown.appsDynamicVnd)})
                  </span>
                  <span>
                    CPU/GPU nền tĩnh:{' '}
                    <strong className="text-[var(--text-primary)]">
                      {formatKwh(breakdown.computeStaticIdleKwh, true)}
                    </strong>{' '}
                    ({formatVnd(breakdown.computeStaticIdleVnd)})
                  </span>
                </div>
              )}

              {/* System & PSU: show itemized breakdown (Motherboard, PSU loss, RAM, Cooling, SSD, Sleep) */}
              {isSystem && breakdown.systemBreakdown.length > 0 && (
                <div className="mt-1.5 ml-5 pl-3 border-l-2 border-[var(--border-hairline)] space-y-1">
                  <button
                    type="button"
                    onClick={() => setShowSystemDetails((v) => !v)}
                    className="inline-flex items-center gap-1 text-[11px] font-medium text-[var(--text-tertiary)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
                  >
                    <span>
                      {showSystemDetails
                        ? 'Ẩn chi tiết bo mạch, PSU, RAM, quạt, SSD & ngủ'
                        : 'Xem chi tiết bo mạch, PSU, RAM, quạt, SSD & ngủ'}
                    </span>
                    <UiIcon
                      name="caret.down"
                      size={11}
                      weight="bold"
                      className={`transition-transform ${showSystemDetails ? 'rotate-180' : ''}`}
                    />
                  </button>
                  {showSystemDetails && (
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-x-6 gap-y-1 pt-0.5 text-[11.5px] font-mono-num">
                      {breakdown.systemBreakdown.map((item) => (
                        <div
                          key={item.id}
                          className="flex items-center justify-between gap-2 text-[var(--text-secondary)]"
                        >
                          <span className="truncate" title={item.name}>
                            {item.name}
                            {item.liveWatts > 0 && !item.isExactSleep && (
                              <span className="text-[var(--text-tertiary)]">
                                {' '}
                                ({formatWatts(item.liveWatts, 1)})
                              </span>
                            )}
                          </span>
                          <span className="whitespace-nowrap shrink-0 text-[var(--text-primary)]">
                            {item.isExactSleep ? '' : '~'}
                            {formatKwh(item.estKwh, true)} · {formatVnd(item.estCostVnd)}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>

      {/* Transparency strip: measured hardware sensors vs model estimates */}
      <div className="pt-2.5 border-t border-[var(--border-hairline)] flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-[var(--text-tertiary)]">
        {breakdown.meteredBySmartPlug ? (
          <span>
            Tổng điện năng được đo trực tiếp từ <strong className="text-[var(--accent-cost)]">ổ cắm thông minh LAN</strong>.
          </span>
        ) : (
          <span>
            Đo thực từ cảm biến:{' '}
            <strong className="font-mono-num text-[var(--accent-cost)]">
              {formatWatts(breakdown.measuredLiveWatts)} ({Math.round(breakdown.measuredSharePct)}%)
            </strong>{' '}
            · Ước tính từ mô hình linh kiện:{' '}
            <strong className="font-mono-num text-[var(--text-primary)]">
              {formatWatts(breakdown.estimatedLiveWatts)} ({100 - Math.round(breakdown.measuredSharePct)}%)
            </strong>
          </span>
        )}
        <span>Nhấn vào từng nhóm hoặc biểu tượng hiệu chỉnh bên dưới để đặt lại công suất thực tế.</span>
      </div>
    </SurfaceCard>
  );
}

export function HardwareView({ snapshot, history, settings, onUpdateSettings }: HardwareViewProps) {
  const [filter, setFilter] = useState<FilterCat>('all');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [removingId, setRemovingId] = useState<string | null>(null);
  const [showAddForm, setShowAddForm] = useState(false);
  const addButton = useRef<HTMLButtonElement>(null);
  const rowButton = useRef<HTMLButtonElement>(null);
  const [newName, setNewName] = useState('');
  const [newWatts, setNewWatts] = useState('15');
  const [newCat, setNewCat] = useState<ComponentCategory>('peripheral');
  const [overrideDraft, setOverrideDraft] = useState('');

  const components = snapshot?.components ?? [];
  const filtered = filter === 'all' ? components : components.filter((c) => c.category === filter);
  const totalW = components.reduce((sum, comp) => sum + comp.watts, 0);

  const closeRow = () => {
    setEditingId(null);
    setRemovingId(null);
    rowButton.current?.focus();
  };

  const setOverride = (id: string, patch: { watts?: number | null; enabled?: boolean }) => {
    const next = { ...settings.componentOverrides };
    next[id] = { ...next[id], ...patch };
    if (next[id].watts == null && next[id].enabled !== false) delete next[id];
    onUpdateSettings({ componentOverrides: next });
    closeRow();
  };

  const closeAddForm = () => {
    setShowAddForm(false);
    setNewName('');
    setNewWatts('15');
    setNewCat('peripheral');
    addButton.current?.focus();
  };

  const addCustomAccessory = () => {
    const trimmed = newName.trim();
    const watts = Number(newWatts);
    if (!trimmed || !Number.isFinite(watts) || watts < 0.5 || watts > 2000) return;
    const item: CustomAccessory = {
      id: `custom-${Date.now()}`,
      name: trimmed,
      category: newCat,
      subType: 'custom',
      watts,
      enabled: true,
      details: 'Thiết bị dùng chung ổ điện với PC',
    };
    onUpdateSettings({ customAccessories: [...settings.customAccessories, item] });
    if (filter !== 'all') setFilter(newCat);
    closeAddForm();
  };

  const removeCustomAccessory = (id: string) => {
    onUpdateSettings({
      customAccessories: settings.customAccessories.filter((a) => a.id !== id),
    });
    setRemovingId(null);
    addButton.current?.focus();
  };

  const toggleCustomAccessory = (id: string) => {
    onUpdateSettings({
      customAccessories: settings.customAccessories.map((a) =>
        a.id === id ? { ...a, enabled: !a.enabled } : a
      ),
    });
  };

  return (
    <div className="space-y-4 pb-6">
      <div className="flex items-center justify-between gap-4">
        <h1 className="text-[24px] font-semibold tracking-tight">Linh kiện và ngoại vi</h1>
        <Button
          ref={addButton}
          variant="primary"
          size="md"
          leadingIcon="plus"
          aria-expanded={showAddForm}
          onClick={() => {
            if (showAddForm) return closeAddForm();
            setEditingId(null);
            setRemovingId(null);
            setNewCat(filter === 'display' || filter === 'system' ? filter : 'peripheral');
            setShowAddForm(true);
          }}
        >
          Thêm thiết bị
        </Button>
      </div>

      <Collapsible open={showAddForm}>
        <form
          className="ios-card p-4"
          onSubmit={(e) => {
            e.preventDefault();
            addCustomAccessory();
          }}
          onKeyDown={(e) => {
            if (e.key === 'Escape') closeAddForm();
          }}
        >
          <h2 className="text-[14px] font-semibold mb-3">Thiết bị dùng chung ổ điện với PC</h2>
          <div className="grid grid-cols-[1fr_150px_140px_auto] gap-3 items-end text-[12px] text-[var(--text-secondary)]">
            <label className="space-y-1.5">
              <span className="block">Tên thiết bị</span>
              <TextInput
                autoFocus
                required
                pattern=".*\S.*"
                type="text"
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                placeholder="Ví dụ, loa hoặc đèn bàn"
              />
            </label>
            <label className="space-y-1.5">
              <span className="block">Công suất (W)</span>
              <TextInput
                type="number"
                required
                min={0.5}
                max={2000}
                step="any"
                value={newWatts}
                onChange={(e) => setNewWatts(e.target.value)}
              />
            </label>
            <div className="space-y-1.5">
              <span className="block">Nhóm</span>
              <SelectDropdown<ComponentCategory>
                ariaLabel="Nhóm thiết bị"
                value={newCat}
                onChange={setNewCat}
                className="w-full"
                options={[
                  { value: 'peripheral', label: 'Ngoại vi', icon: 'hw.keyboard', color: 'var(--cat-peripheral)' },
                  { value: 'display', label: 'Màn hình', icon: 'hw.monitor', color: 'var(--cat-display)' },
                  { value: 'system', label: 'Hệ thống', icon: 'hw.psu', color: 'var(--cat-system)' },
                ]}
              />
            </div>
            <div className="flex items-center gap-2">
              <Button variant="secondary" size="md" onClick={closeAddForm}>Hủy</Button>
              <Button type="submit" variant="primary" size="md">Lưu</Button>
            </div>
          </div>
        </form>
      </Collapsible>

      <PowerBreakdown snapshot={snapshot} settings={settings} />

      <TemperatureChart snapshot={snapshot} />

      <HardwareEnergyBreakdownCard
        snapshot={snapshot}
        history={history}
        settings={settings}
        activeFilter={filter}
        onSelectCategory={(cat) => {
          setFilter((prev) => (prev === cat ? 'all' : cat));
          setEditingId(null);
          setRemovingId(null);
        }}
      />

      <SegmentedControl<FilterCat>
        id="hw-filter"
        size="sm"
        value={filter}
        onChange={(next) => {
          setFilter(next);
          setEditingId(null);
          setRemovingId(null);
        }}
        options={[
          { value: 'all', label: `Tất cả (${components.length})` },
          ...categories,
        ]}
      />

      {snapshot && (
        <SurfaceCard padding="none" className="overflow-hidden">
          {filtered.length > 0 && (
            <div className="flex items-center gap-3.5 px-4 py-2.5 bg-[var(--bg-subtle)]/60 border-b border-[var(--border-hairline)] text-[11.5px] font-semibold text-[var(--text-secondary)]">
              <div className="flex-1 min-w-0">Thiết bị</div>
              <div className="w-28 shrink-0">Nguồn số liệu</div>
              <div className="shrink-0 w-[132px] xl:w-[166px] text-right">Công suất</div>
              <div className="w-[92px] shrink-0 text-right">Hiệu chỉnh</div>
            </div>
          )}
          <div className="divide-y divide-[var(--border-hairline)]">
          {filtered.length === 0 && (
            <p role="status" className="py-10 text-center text-[13px] text-[var(--text-secondary)]">
              {filter === 'all' ? 'Chưa phát hiện thiết bị.' : 'Chưa có thiết bị thuộc nhóm này.'}
            </p>
          )}
          {filtered.map((comp) => {
            const color = `var(--cat-${comp.category})`;
            const isEditing = editingId === comp.id;
            const isCustom = comp.id.startsWith('custom-');
            const canCalibrate = comp.id !== 'psu-loss' && comp.source !== 'sensor';
            const missingSensor = !Number.isFinite(comp.watts) || (comp.source === 'sensor' && comp.watts < 0);
            const safeWatts = missingSensor ? 0 : comp.watts;
            const pct = totalW > 0 && !missingSensor ? (safeWatts / totalW) * 100 : 0;
            const name = comp.id === 'psu-loss' ? 'Hao hụt bộ nguồn (PSU)' : comp.name;
            const detail = [comp.connectionType, comp.details].filter(Boolean).join(' · ');
            const enabled = comp.enabled !== false;
            const src = sourceMeta[comp.source] ?? sourceMeta.estimated;

            return (
              <div key={comp.id} className="px-4 py-3">
                <div className="flex items-center gap-3.5">
                  <IconBadge
                    icon={getHardwareIconName(comp.subType)}
                    accent={color}
                    size="lg"
                    tintPercent={12}
                    className="rounded-lg"
                  />

                  <div className="flex-1 min-w-0">
                    <div
                      tabIndex={0}
                      className="truncate text-[13.5px] font-semibold outline-none focus-visible:underline"
                      title={name}
                    >
                      {name}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-secondary)] mt-0.5 truncate" title={detail}>
                      {detail || '—'}
                    </div>
                  </div>

                  <div className="w-28 shrink-0 text-[11.5px] text-[var(--text-secondary)]">
                    <span className={`inline-flex items-center rounded-full px-2 py-0.5 text-[10.5px] font-semibold ${src.badgeClass}`}>
                      {src.label}
                    </span>
                    <div className="mt-1 inline-flex items-center gap-1.5">
                      <span className={`h-1.5 w-1.5 rounded-full ${enabled && comp.status === 'active'
                        ? 'bg-[var(--accent-cost)]' : 'bg-[var(--text-tertiary)]'}`} />
                      {enabled ? statusLabels[comp.status] : 'Đã loại trừ'}
                    </div>
                  </div>

                  <div className="shrink-0 w-[132px] xl:w-[166px] text-right">
                    <div className="font-mono-num text-[14px] font-semibold">
                      {missingSensor ? '—' : formatWatts(safeWatts, safeWatts < 10 ? 2 : 1)}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <ProgressBar
                        value={pct}
                        color={`var(--bar-${comp.category})`}
                        size="xs"
                        className="flex-1"
                      />
                      <span title="Tỷ lệ trong tổng công suất linh kiện và ngoại vi" className="w-12 font-mono-num text-[11px] text-[var(--text-secondary)]">
                        {missingSensor ? '—' : pct > 0 && pct < 0.1 ? '<0,1%' : `${pct.toFixed(1).replace('.', ',')}%`}
                      </span>
                    </div>
                  </div>

                  <div className="w-[92px] shrink-0 flex items-center gap-2 justify-end">
                    {isCustom ? (
                      <>
                        <Switch
                          size="sm"
                          checked={enabled}
                          ariaLabel={`Tính ${name} vào tổng công suất`}
                          onChange={() => toggleCustomAccessory(comp.id)}
                        />
                        <Button
                          variant="ghost"
                          size="icon"
                          onClick={(event) => {
                            rowButton.current = event.currentTarget;
                            setEditingId(null);
                            setRemovingId(removingId === comp.id ? null : comp.id);
                          }}
                          aria-expanded={removingId === comp.id}
                          className="hover:text-[var(--accent-danger)]"
                          title={`Xóa ${name}`}
                        >
                          <UiIcon name="trash" size={16} />
                        </Button>
                      </>
                    ) : canCalibrate && (
                      <Button
                        variant={isEditing ? 'chip' : 'ghost'}
                        size="icon"
                        active={isEditing}
                        aria-expanded={isEditing}
                        onClick={(event) => {
                          rowButton.current = event.currentTarget;
                          setEditingId(isEditing ? null : comp.id);
                          setRemovingId(null);
                          setOverrideDraft(String(comp.overrideWatts ?? comp.baseWatts ?? comp.watts));
                        }}
                        title={`Hiệu chỉnh công suất của ${name}`}
                      >
                        <UiIcon name="sliders" size={17} />
                      </Button>
                    )}
                  </div>
                </div>

                <Collapsible open={removingId === comp.id}>
                  <div
                    className="mt-3 flex items-center justify-end gap-2 text-[12px]"
                    onKeyDown={(e) => { if (e.key === 'Escape') closeRow(); }}
                  >
                    <span className="mr-2 truncate">Xóa thiết bị {name}?</span>
                    <Button variant="secondary" size="sm" autoFocus onClick={closeRow}>Hủy</Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => removeCustomAccessory(comp.id)}
                      className="font-semibold text-[var(--accent-danger)]"
                    >
                      Xóa thiết bị
                    </Button>
                  </div>
                </Collapsible>

                <Collapsible open={isEditing}>
                  <form
                    onKeyDown={(e) => { if (e.key === 'Escape') closeRow(); }}
                    onSubmit={(e) => {
                      e.preventDefault();
                      if (!overrideDraft.trim()) return;
                      const watts = Number(overrideDraft);
                      if (!Number.isFinite(watts) || watts < 0 || watts > 500) return;
                      setOverride(comp.id, { watts, enabled: true });
                    }}
                  >
                    <div className="mt-3 rounded-lg bg-[var(--bg-subtle)]/60 p-3 flex flex-wrap items-center justify-between gap-3">
                      <label className="flex items-center gap-2.5 text-[12px] text-[var(--text-secondary)]">
                        Công suất (W)
                        <span className="w-24">
                          <TextInput
                            autoFocus
                            type="number"
                            required
                            min={0}
                            max={500}
                            step="any"
                            value={overrideDraft}
                            onChange={(e) => setOverrideDraft(e.target.value)}
                          />
                        </span>
                      </label>
                      <div className="flex items-center gap-2">
                        <Button variant="secondary" size="sm" onClick={() => setOverride(comp.id, { enabled: !enabled })}>
                          {enabled ? 'Loại khỏi tổng' : 'Tính vào tổng'}
                        </Button>
                        <Button variant="secondary" size="sm" onClick={() => setOverride(comp.id, { watts: null, enabled: true })}>
                          Khôi phục tự động
                        </Button>
                        <Button variant="secondary" size="sm" onClick={closeRow}>Hủy</Button>
                        <Button type="submit" variant="primary" size="sm">Lưu</Button>
                      </div>
                    </div>
                  </form>
                </Collapsible>
              </div>
            );
          })}
          </div>
        </SurfaceCard>
      )}
    </div>
  );
}
