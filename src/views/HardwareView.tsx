import { useRef, useState } from 'react';
import type {
  AppSettings,
  ComponentCategory,
  CustomAccessory,
  LiveSnapshot,
} from '../types/telemetry';
import { SelectDropdown } from '../components/SelectDropdown';
import { AnimatedNumber } from '../components/AnimatedNumber';
import { formatVnd, formatWatts } from '../lib/format';
import { getMarginalRateVndPerKwh } from '../lib/tariff';
import {
  Button,
  Collapsible,
  getHardwareIconName,
  IconBadge,
  ProgressBar,
  SegmentedControl,
  Switch,
  TextInput,
  UiIcon,
} from '../ui';

interface HardwareViewProps {
  snapshot: LiveSnapshot | null;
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

const sourceLabels = {
  sensor: 'Cảm biến',
  'usb-spec': 'Thông số USB',
  custom: 'Tùy chỉnh',
  estimated: 'Ước tính',
};

const statusLabels = {
  active: 'Hoạt động',
  idle: 'Nhàn rỗi',
  standby: 'Chờ',
  disconnected: 'Mất kết nối',
};

function PowerBreakdown({ snapshot, settings }: Pick<HardwareViewProps, 'snapshot' | 'settings'>) {
  const rate = getMarginalRateVndPerKwh(snapshot?.monthKwh ?? 0, settings);
  const plug = snapshot?.smartPlug;
  const metered = plug?.enabled && plug.connected && plug.wallWatts != null && plug.wallWatts > 5;
  const groups = categories.map((cat) => ({
    ...cat,
    watts: snapshot?.categoryWatts[cat.value] ?? 0,
  }));
  // A smart plug can measure less than the sum of the modeled components.
  const total = groups.reduce((sum, cat) => sum + cat.watts, 0);

  if (!snapshot) {
    return (
      <div role="status" className="ios-card py-10 text-center text-[13px] text-[var(--text-secondary)]">
        Đang chờ dữ liệu công suất…
      </div>
    );
  }

  return (
    <section className="ios-card px-5 py-4">
      <div className="flex items-center justify-between gap-6">
        <div className="min-w-0">
          <h2 className="truncate text-[12px] font-medium text-[var(--text-secondary)]">
            {metered ? `Đo tại ổ cắm · ${plug.providerLabel}` : 'Công suất ước tính tại ổ cắm'}
          </h2>
          <div className="flex items-baseline gap-3 mt-0.5">
            <AnimatedNumber
              value={snapshot.wallWatts}
              formatter={(v) => formatWatts(v)}
              className="text-[30px] font-semibold tracking-tight"
            />
            <span className="font-mono-num text-[12px] text-[var(--accent-cost)]">
              ≈ {formatVnd((snapshot.wallWatts / 1000) * rate)}/giờ
            </span>
          </div>
        </div>
        <dl className="flex shrink-0 gap-6 text-[12px] text-[var(--text-secondary)]">
          <div>
            <dt>Nội bộ PC (DC)</dt>
            <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">{formatWatts(snapshot.dcInternalWatts)}</dd>
          </div>
          <div>
            <dt>Hao hụt PSU</dt>
            <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">{formatWatts(snapshot.psuLossWatts)}</dd>
          </div>
          <div>
            <dt>Hiệu suất PSU</dt>
            <dd className="font-mono-num text-[15px] text-[var(--text-primary)] mt-1">{Math.round(snapshot.psuEfficiency * 100)}%</dd>
          </div>
        </dl>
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
      <dl aria-label="Phân bổ công suất theo nhóm" className="mt-3 flex justify-between gap-2 text-[12px]">
        {groups.map(({ value, label, watts }) => (
          <div key={value} className="flex items-center gap-1.5">
            <dt className="flex items-center gap-1.5 text-[var(--text-secondary)]">
              <span className="w-2 h-2 rounded-sm" style={{ background: `var(--bar-${value})` }} />{label}
            </dt>
            <dd className="font-mono-num">{formatWatts(watts)}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

export function HardwareView({ snapshot, settings, onUpdateSettings }: HardwareViewProps) {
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
        <section className="ios-card divide-y divide-[var(--border-hairline)]">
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
            const pct = totalW > 0 ? (comp.watts / totalW) * 100 : 0;
            const name = comp.id === 'psu-loss' ? 'Hao hụt bộ nguồn (PSU)' : comp.name;
            const detail = [comp.connectionType, comp.details].filter(Boolean).join(' · ');
            const enabled = comp.enabled !== false;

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
                    <div className="truncate text-[13.5px] font-semibold" title={name}>{name}</div>
                    <div className="text-[11.5px] text-[var(--text-secondary)] mt-0.5 truncate" title={detail}>
                      {detail}
                    </div>
                  </div>

                  <div className="w-24 shrink-0 text-[11.5px] text-[var(--text-secondary)]">
                    <div>{sourceLabels[comp.source]}</div>
                    <div className="mt-0.5 inline-flex items-center gap-1.5">
                      <span className={`h-1.5 w-1.5 rounded-full ${enabled && comp.status === 'active'
                        ? 'bg-[var(--accent-cost)]' : 'bg-[var(--text-tertiary)]'}`} />
                      {enabled ? statusLabels[comp.status] : 'Đã loại trừ'}
                    </div>
                  </div>

                  <div className="shrink-0 w-[132px] xl:w-[166px] text-right">
                    <div className="font-mono-num text-[14px] font-semibold">
                      {formatWatts(comp.watts, comp.watts < 10 ? 2 : 1)}
                    </div>
                    <div className="flex items-center gap-1.5">
                      <ProgressBar
                        value={pct}
                        color={`var(--bar-${comp.category})`}
                        size="xs"
                        className="flex-1"
                      />
                      <span title="Tỷ lệ trong tổng công suất linh kiện và ngoại vi" className="w-12 font-mono-num text-[11px] text-[var(--text-secondary)]">
                        {pct > 0 && pct < 0.1 ? '<0,1%' : `${pct.toFixed(1).replace('.', ',')}%`}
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
        </section>
      )}
    </div>
  );
}
