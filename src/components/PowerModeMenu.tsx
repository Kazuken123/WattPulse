import { useMemo } from 'react';
import type { PowerModeId } from '../types/telemetry';
import { getPowerModeProfile, POWER_MODES } from '../lib/powerModes';
import {
  getPowerModeMeta,
  Select,
  UiIcon,
  type SelectOption,
  type UiMotionPreset,
  type UiVars,
} from '../ui';

interface PowerModeMenuProps {
  selectedMode: PowerModeId;
  effectiveMode: PowerModeId;
  disabled?: boolean;
  busy?: boolean;
  onSelectMode: (mode: PowerModeId) => void;
  motionPreset?: UiMotionPreset;
  vars?: UiVars;
}

/**
 * Specialized Power Mode selector inheriting directly from the shared `Select`
 * and `getPowerModeMeta` icon bundles.
 */
export function PowerModeMenu({
  selectedMode,
  effectiveMode,
  disabled = false,
  busy = false,
  onSelectMode,
  motionPreset = 'snappy',
  vars,
}: PowerModeMenuProps) {
  const activeProfile = getPowerModeProfile(effectiveMode);
  const activeMeta = getPowerModeMeta(effectiveMode);
  const isAutoBoosted = effectiveMode !== selectedMode;

  const options = useMemo<SelectOption<PowerModeId>[]>(
    () =>
      POWER_MODES.map((mode) => {
        const meta = getPowerModeMeta(mode.id);
        return {
          value: mode.id,
          label: mode.name,
          description: meta.shortSummary,
          icon: meta.iconName,
          color: meta.accentVar,
        };
      }),
    []
  );

  return (
    <Select<PowerModeId>
      value={selectedMode}
      options={options}
      onChange={onSelectMode}
      disabled={disabled}
      busy={busy}
      align="right"
      size="sm"
      triggerVariant="subtle"
      optionLayout="rich"
      popoverWidth={298}
      popoverMaxWidth={310}
      matchTriggerWidth={false}
      animateTriggerValue
      staggerOptions
      triggerKey={effectiveMode}
      ariaLabel="Chế độ điện"
      title={`Chế độ điện: ${activeProfile.name}${isAutoBoosted ? ' (Auto-Boost)' : ''}`}
      header="Chế độ điện"
      headerBadge={
        isAutoBoosted ? (
          <span className="rounded-full bg-[var(--accent-energy-soft)] px-1.5 py-0.5 text-[10px] font-semibold text-[var(--accent-energy)]">
            Auto-Boost
          </span>
        ) : undefined
      }
      triggerClassName="h-[32px] gap-1.5 px-2.5 text-[12px] rounded-[7px]"
      motionPreset={motionPreset}
      vars={vars}
      renderTriggerValue={() => (
        <span className="inline-flex items-center gap-1.5">
          <UiIcon
            name={activeMeta.iconName}
            size={15}
            weight="fill"
            color={activeMeta.accentVar}
          />
          <span className="whitespace-nowrap">{activeProfile.name}</span>
          {isAutoBoosted && (
            <span className="rounded px-1 py-[1px] text-[10px] font-semibold leading-none bg-[var(--accent-energy-soft)] text-[var(--accent-energy)]">
              Auto
            </span>
          )}
        </span>
      )}
    />
  );
}
