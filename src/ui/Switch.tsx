import type { CSSProperties, ReactNode } from 'react';
import { motion } from 'motion/react';
import {
  resolveMotion,
  UI_SPRING,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { cx, resolveUiStyle, type UiVars } from './tokens';

export type SwitchSize = 'sm' | 'md' | 'lg';

export interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  label?: ReactNode;
  description?: ReactNode;
  ariaLabel?: string;
  size?: SwitchSize;
  labelPosition?: 'left' | 'right';
  accent?: string;
  disabled?: boolean;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
}

const SWITCH_METRICS: Record<
  SwitchSize,
  { track: string; thumb: string; translateX: number }
> = {
  sm: { track: 'w-8 h-[18px]', thumb: 'h-3.5 w-3.5', translateX: 14 },
  md: { track: 'w-9 h-[20px]', thumb: 'h-4 w-4', translateX: 16 },
  lg: { track: 'w-11 h-6', thumb: 'h-5 w-5', translateX: 20 },
};

/**
 * Shared spring-animated Switch component used across SettingsView, PowerBudgetView,
 * and HardwareView. Supports `sm | md | lg`, optional description, left/right label,
 * custom accent color, motion presets, and `--ui-switch-*` variable overrides.
 */
export function Switch({
  checked,
  onChange,
  label,
  description,
  ariaLabel,
  size = 'md',
  labelPosition = 'left',
  accent,
  disabled = false,
  motionPreset = 'snappy',
  motionOverrides,
  vars,
  className,
  style,
}: SwitchProps) {
  const m = resolveMotion(motionPreset, motionOverrides);
  const metrics = SWITCH_METRICS[size];
  const mergedVars: UiVars | undefined = accent
    ? { ...vars, switchTrackOn: accent, accent }
    : vars;

  const trackNode = (
    <motion.span
      aria-hidden="true"
      whileTap={disabled || m.disabled ? undefined : { scale: 0.93 }}
      transition={{ duration: 0.08 }}
      style={{
        backgroundColor: checked
          ? 'var(--ui-switch-track-on)'
          : 'var(--ui-switch-track-off)',
      }}
      className={cx(
        'relative inline-flex shrink-0 items-center rounded-full p-0.5 transition-colors duration-200',
        metrics.track
      )}
    >
      <motion.span
        initial={false}
        animate={{ x: checked ? metrics.translateX : 0 }}
        transition={
          m.disabled
            ? { duration: 0 }
            : motionOverrides
              ? m.spring
              : UI_SPRING.switchThumb
        }
        style={{ backgroundColor: 'var(--ui-switch-thumb)' }}
        className={cx('block rounded-full shadow-sm', metrics.thumb)}
      />
    </motion.span>
  );

  if (!label && !description) {
    return (
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-label={ariaLabel}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        style={resolveUiStyle(mergedVars, style)}
        className={cx(
          'inline-flex shrink-0 items-center rounded-full cursor-pointer disabled:opacity-50',
          className
        )}
      >
        {trackNode}
      </button>
    );
  }

  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      style={resolveUiStyle(mergedVars, style)}
      className={cx(
        'group flex items-center gap-3 rounded-md text-left cursor-pointer disabled:opacity-50',
        labelPosition === 'left' ? 'w-full justify-between' : 'justify-start',
        Boolean(description) && 'items-start',
        className
      )}
    >
      {labelPosition === 'right' && (
        <span className={Boolean(description) ? 'mt-0.5' : undefined}>{trackNode}</span>
      )}
      <span className="min-w-0">
        {label && (
          <span
            className={cx(
              'block font-medium text-[var(--ui-text)] transition-colors duration-150 group-hover:text-[var(--ui-accent)]',
              size === 'sm' ? 'text-[12.5px] leading-snug' : 'text-[13px] leading-snug'
            )}
          >
            {label}
          </span>
        )}
        {description && (
          <span className="mt-1 block text-[12px] leading-relaxed text-[var(--ui-text-muted)]">
            {description}
          </span>
        )}
      </span>
      {labelPosition === 'left' && (
        <span className={Boolean(description) ? 'mt-0.5' : undefined}>{trackNode}</span>
      )}
    </button>
  );
}
