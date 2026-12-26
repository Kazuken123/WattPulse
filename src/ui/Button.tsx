import { forwardRef, type ButtonHTMLAttributes, type CSSProperties, type ReactNode } from 'react';
import { motion } from 'motion/react';
import { renderUiIcon, type UiIconProp } from './icons';
import {
  resolveMotion,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { createUiPreset, cx, resolveUiStyle, type UiVars } from './tokens';

export type ButtonVariant =
  | 'primary'
  | 'secondary'
  | 'subtle'
  | 'ghost'
  | 'danger'
  | 'dangerSolid'
  | 'chip';

export type ButtonSize = 'xs' | 'sm' | 'md' | 'lg' | 'icon';

export interface ButtonProps
  extends Omit<
    ButtonHTMLAttributes<HTMLButtonElement>,
    'onAnimationStart' | 'onDrag' | 'onDragStart' | 'onDragEnd'
  > {
  variant?: ButtonVariant;
  size?: ButtonSize;
  active?: boolean;
  loading?: boolean;
  icon?: UiIconProp;
  iconRight?: UiIconProp;
  leadingIcon?: UiIconProp;
  trailingIcon?: UiIconProp;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  style?: CSSProperties;
  children?: ReactNode;
}

const BUTTON_SIZE_CLASSES: Record<ButtonSize, string> = {
  xs: 'h-[28px] px-2.5 text-[11.5px] gap-1.5 rounded-[var(--ui-radius-sm)]',
  sm: 'min-h-[32px] px-3 py-1.5 text-[12px] gap-1.5 rounded-[var(--ui-radius-sm)]',
  md: 'min-h-[36px] px-3.5 py-2 text-[12.5px] gap-2 rounded-[var(--ui-radius-sm)]',
  lg: 'min-h-[42px] px-4 py-2.5 text-[13.5px] gap-2 rounded-[var(--ui-radius-md)]',
  icon: 'h-8 w-8 p-0 rounded-[var(--ui-radius-sm)]',
};

const BUTTON_VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    'border border-transparent bg-[var(--ui-accent-fill)] text-white font-semibold hover:brightness-95 active:brightness-90',
  secondary:
    'border border-[var(--ui-border-strong)] bg-transparent text-[var(--ui-text)] font-medium hover:bg-[var(--ui-surface-hover)]',
  subtle:
    'border border-[var(--ui-border)] bg-[var(--ui-surface)] text-[var(--ui-text)] font-medium hover:border-[var(--ui-border-strong)] hover:bg-[var(--ui-surface-hover)]',
  ghost:
    'border border-transparent bg-transparent text-[var(--ui-text-muted)] font-medium hover:bg-[var(--ui-surface-hover)] hover:text-[var(--ui-text)]',
  danger:
    'border border-[var(--ui-border-strong)] bg-transparent text-[var(--ui-danger)] font-medium hover:bg-[var(--ui-surface-hover)]',
  dangerSolid:
    'border border-transparent bg-[var(--ui-danger-fill)] text-white font-semibold hover:brightness-95 active:brightness-90',
  chip:
    'border border-[var(--ui-border)] bg-transparent text-[var(--ui-text-muted)] font-medium hover:border-[var(--ui-border-strong)] hover:text-[var(--ui-text)] aria-pressed:bg-[var(--ui-accent-soft)] aria-pressed:border-[var(--ui-accent)]/40 aria-pressed:text-[var(--ui-accent)]',
};

/**
 * Unified interactive Button with consistent tap motion, shared icon slots,
 * active/pressed state styling, and `--ui-*` token overrides.
 */
export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  {
    variant = 'secondary',
    size = 'sm',
    active,
    loading = false,
    icon,
    iconRight,
    leadingIcon,
    trailingIcon,
    motionPreset = 'snappy',
    motionOverrides,
    vars,
    className,
    style,
    type = 'button',
    disabled,
    children,
    ...rest
  },
  ref
) {
  const m = resolveMotion(motionPreset, motionOverrides);
  const iconSize = size === 'xs' ? 13 : size === 'sm' ? 14 : size === 'lg' ? 16 : 15;
  const resolvedLeading = leadingIcon ?? icon;
  const resolvedTrailing = trailingIcon ?? iconRight;
  const isDisabled = disabled || loading;

  return (
    <motion.button
      ref={ref}
      type={type}
      disabled={isDisabled}
      aria-busy={loading || undefined}
      aria-pressed={active !== undefined ? active : rest['aria-pressed']}
      whileTap={isDisabled || m.disabled ? undefined : { scale: m.tapScale ?? 0.975 }}
      transition={{ duration: 0.09 }}
      style={resolveUiStyle(vars, style)}
      className={cx(
        'inline-flex shrink-0 items-center justify-center whitespace-nowrap transition-[background-color,border-color,color,filter,opacity] duration-150 cursor-pointer disabled:opacity-60',
        BUTTON_SIZE_CLASSES[size],
        BUTTON_VARIANT_CLASSES[variant],
        className
      )}
      {...rest}
    >
      {loading
        ? renderUiIcon('sync', { size: iconSize, className: 'animate-spin' })
        : renderUiIcon(resolvedLeading, { size: iconSize })}
      {children}
      {!loading && renderUiIcon(resolvedTrailing, { size: iconSize })}
    </motion.button>
  );
});

/**
 * Inheritable ChoiceChip preset built directly on `Button` (`variant="chip"`).
 */
export const ChoiceChip = createUiPreset(Button, {
  variant: 'chip',
  size: 'xs',
});
