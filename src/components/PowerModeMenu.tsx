import { useMemo } from 'react';
import type { PowerModeId } from '../types/telemetry';
import { getPowerModeProfile, POWER_MODES } from '../lib/powerModes';
import { getHudMascot } from '../lib/hudMascot';
import { ActivityIcon, activityNames } from './ActivityArt';
import {
  getPowerModeMeta,
  Select,
  type SelectOption,
  type UiMotionPreset,
  type UiVars,
} from '../ui';

interface PowerModeMenuProps {
  activityRow: number;
  selectedMode: PowerModeId;
  effectiveMode: PowerModeId;
  boostReason?: string | null;
  disabled?: boolean;
  busy?: boolean;
  onSelectMode: (mode: PowerModeId) => void;
  motionPreset?: UiMotionPreset;
  vars?: UiVars;
}

/**
 * The trigger shows the current activity, while the menu selects a power profile.
 */
export function PowerModeMenu({
  activityRow,
  selectedMode,
  effectiveMode,
  boostReason = null,
  disabled = false,
  busy = false,
  onSelectMode,
  motionPreset = 'snappy',
  vars,
}: PowerModeMenuProps) {
  const activeProfile = getPowerModeProfile(effectiveMode);
  const activity = activityRow >= 4 ? activityNames[activityRow] : null;
  const isAutoBoosted = effectiveMode !== selectedMode;

  const options = useMemo<SelectOption<PowerModeId>[]>(
    () =>
      POWER_MODES.map((mode) => {
        const meta = getPowerModeMeta(mode.id);
        const isSavedWhileBoosted = isAutoBoosted && mode.id === selectedMode;
        const isEffectiveWhileBoosted = isAutoBoosted && mode.id === effectiveMode;
        return {
          value: mode.id,
          label: mode.name,
          description: isSavedWhileBoosted
            ? `Đã chọn · Chọn lại để hủy Auto-Boost`
            : meta.shortSummary,
          icon: <ActivityIcon row={getHudMascot('standard', mode.id, '').row} />,
          color: meta.accentVar,
          badge: isSavedWhileBoosted ? (
            <span className="shrink-0 rounded-full bg-[var(--accent-energy-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--accent-energy)]">
              Đã chọn
            </span>
          ) : isEffectiveWhileBoosted ? (
            <span className="shrink-0 rounded-full bg-[var(--accent-warn-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--accent-warn)]">
              Đang chạy
            </span>
          ) : undefined,
        };
      }),
    [effectiveMode, isAutoBoosted, selectedMode]
  );

  const boostSummary = boostReason ? `Auto-Boost · ${boostReason}` : 'Auto-Boost';
  const modeLabel = `Chế độ điện: ${activeProfile.name}${activity ? ` · ${activity}` : ''}`;

  return (
    <Select<PowerModeId>
      value={selectedMode}
      options={options}
      onChange={onSelectMode}
      allowReselect={isAutoBoosted}
      disabled={disabled}
      busy={busy}
      align="right"
      size="sm"
      triggerVariant="subtle"
      optionLayout="rich"
      popoverWidth={316}
      popoverMaxWidth={332}
      matchTriggerWidth={false}
      animateTriggerValue
      staggerOptions
      triggerKey={`${effectiveMode}-${selectedMode}-${activityRow}-${boostReason ?? ''}`}
      ariaLabel={modeLabel}
      title={`${modeLabel}${isAutoBoosted ? ` · ${boostSummary} (đã lưu: ${getPowerModeProfile(selectedMode).name} — chọn lại để hủy)` : ''}`}
      header={
        isAutoBoosted
          ? `Đã chọn · ${getPowerModeProfile(selectedMode).name}`
          : 'Chế độ điện'
      }
      headerBadge={
        isAutoBoosted ? (
          <span className="rounded-full bg-[var(--accent-energy-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--accent-energy)]">
            {boostSummary}
          </span>
        ) : undefined
      }
      footer={
        isAutoBoosted ? (
          <div className="px-2.5 pt-1.5 pb-1 text-[11px] text-[var(--ui-text-muted)] border-t border-[var(--ui-border)] mt-1">
            Chọn lại <strong className="text-[var(--ui-text)]">{getPowerModeProfile(selectedMode).name}</strong> để hủy Auto-Boost.
          </div>
        ) : undefined
      }
      triggerClassName="h-[32px] gap-1.5 px-2.5 text-[12px] rounded-[5px]"
      motionPreset={motionPreset}
      vars={vars}
      renderTriggerValue={() => (
        <span className="inline-flex items-center gap-1.5">
          <span className="text-[var(--pixel-accent)]"><ActivityIcon row={activityRow} /></span>
          <span className="whitespace-nowrap">{activeProfile.name}</span>
          {activity && (
            <span className="hidden min-[1120px]:inline whitespace-nowrap text-[var(--pixel-accent)]">
              · {activity}
            </span>
          )}
          {isAutoBoosted && (
            <span className="rounded-sm px-1 py-[1px] text-[10px] font-semibold leading-tight bg-[var(--pixel-soft)] text-[var(--pixel-accent)]">
              Auto
            </span>
          )}
        </span>
      )}
    />
  );
}
