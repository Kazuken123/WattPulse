import { useId, type CSSProperties } from 'react';
import { motion } from 'motion/react';
import { renderUiIcon, type UiIconProp } from './icons';
import {
  resolveMotion,
  UI_SPRING,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { cx, resolveUiStyle, type UiVars } from './tokens';

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: UiIconProp;
  accentColor?: string;
  disabled?: boolean;
}

export type SegmentedSize = 'xs' | 'sm' | 'md';

export interface SegmentedControlProps<T extends string> {
  id?: string;
  options: SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
  size?: SegmentedSize;
  variant?: 'subtle' | 'bordered';
  fullWidth?: boolean;
  disabled?: boolean;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
}

const SEGMENT_PADDING: Record<SegmentedSize, string> = {
  xs: 'px-2.5 min-h-[26px] text-[11.5px]',
  sm: 'px-3 min-h-[30px] text-xs',
  md: 'px-3.5 min-h-[34px] text-[13px]',
};

/**
 * Shared spring-animated SegmentedControl with sliding layoutId active pill,
 * shared icon support, and per-page `--ui-*` token overrides.
 */
export function SegmentedControl<T extends string>({
  id,
  options,
  value,
  onChange,
  size = 'md',
  variant = 'subtle',
  fullWidth = false,
  disabled = false,
  motionPreset = 'smooth',
  motionOverrides,
  vars,
  className,
  style,
}: SegmentedControlProps<T>) {
  const autoId = useId();
  const groupId = id ?? autoId;
  const m = resolveMotion(motionPreset, motionOverrides);
  const pad = SEGMENT_PADDING[size];

  return (
    <div
      id={id}
      style={resolveUiStyle(vars, style)}
      className={cx(
        'relative isolate inline-flex flex-wrap items-center p-[3px] rounded-[var(--ui-radius-md)] bg-[var(--ui-surface-subtle)]',
        variant === 'bordered' && 'border border-[var(--ui-border)]',
        fullWidth && 'w-full',
        disabled && 'opacity-65',
        className
      )}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        const accent = opt.accentColor;
        const optDisabled = disabled || opt.disabled;

        return (
          <motion.button
            key={opt.value}
            type="button"
            disabled={optDisabled}
            aria-pressed={active}
            whileTap={optDisabled || m.disabled ? undefined : { scale: 0.98 }}
            transition={{ duration: 0.08 }}
            onClick={() => !optDisabled && onChange(opt.value)}
            className={cx(
              'relative z-10 flex items-center justify-center gap-1.5 rounded-[7px] font-medium transition-colors duration-200 cursor-pointer whitespace-nowrap disabled:opacity-45 disabled:cursor-not-allowed',
              pad,
              fullWidth && 'flex-1',
              active
                ? 'text-[var(--ui-text)]'
                : 'text-[var(--ui-text-muted)] hover:text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)]'
            )}
            style={active && accent ? { color: accent } : undefined}
          >
            {active && (
              <motion.div
                layoutId={`segment-pill-${groupId}`}
                layoutDependency={value}
                transition={
                  m.disabled
                    ? { duration: 0 }
                    : motionOverrides
                      ? m.spring
                      : UI_SPRING.pill
                }
                className="absolute inset-0 rounded-[7px] -z-10"
                style={{
                  background: accent
                    ? `color-mix(in srgb, ${accent} 12%, var(--ui-surface-elevated))`
                    : 'var(--ui-surface-elevated)',
                  border: accent
                    ? `1px solid color-mix(in srgb, ${accent} 28%, var(--ui-border))`
                    : '1px solid var(--ui-border)',
                  boxShadow: '0 1px 4px #08173522',
                }}
              />
            )}
            {renderUiIcon(opt.icon, {
              size: size === 'xs' ? 12 : 13,
              weight: active ? 'fill' : 'duotone',
            })}
            {opt.label}
          </motion.button>
        );
      })}
    </div>
  );
}
