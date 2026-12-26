import { forwardRef, type CSSProperties, type InputHTMLAttributes, type ReactNode } from 'react';
import { renderUiIcon, UiIcon, type UiIconProp } from './icons';
import { cx, resolveUiStyle, type UiVars } from './tokens';

export interface TextInputProps
  extends Omit<InputHTMLAttributes<HTMLInputElement>, 'size'> {
  size?: 'sm' | 'md';
  leadingIcon?: UiIconProp;
  clearable?: boolean;
  onClear?: () => void;
  invalid?: boolean;
  vars?: UiVars;
  wrapperClassName?: string;
}

export const TextInput = forwardRef<HTMLInputElement, TextInputProps>(function TextInput(
  {
    size = 'md',
    leadingIcon,
    clearable = false,
    onClear,
    invalid,
    vars,
    className,
    wrapperClassName,
    style,
    value,
    ...rest
  },
  ref
) {
  const hasLeading = Boolean(leadingIcon);
  const showClear = clearable && Boolean(value) && Boolean(onClear);

  const inputEl = (
    <input
      ref={ref}
      value={value}
      aria-invalid={invalid || rest['aria-invalid']}
      style={!hasLeading && !showClear ? resolveUiStyle(vars, style) : style}
      className={cx(
        'w-full min-w-0 rounded-[var(--ui-radius-sm)] border border-[var(--ui-border-strong)] bg-[var(--ui-surface-elevated)] text-[var(--ui-text)] transition-colors duration-150 focus:border-[var(--ui-accent)] aria-invalid:border-[var(--ui-danger)]',
        size === 'sm' ? 'px-2.5 py-1.5 text-[12.5px]' : 'px-3 py-2 text-[13px]',
        hasLeading && 'pl-9',
        showClear && 'pr-8',
        className
      )}
      {...rest}
    />
  );

  if (!hasLeading && !showClear) return inputEl;

  return (
    <div style={resolveUiStyle(vars)} className={cx('relative w-full min-w-0', wrapperClassName)}>
      {hasLeading && (
        <span className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-[var(--ui-text-subtle)]">
          {renderUiIcon(leadingIcon, { size: 15 })}
        </span>
      )}
      {inputEl}
      {showClear && (
        <button
          type="button"
          aria-label="Xóa nội dung"
          onClick={onClear}
          className="absolute right-1 top-1/2 -translate-y-1/2 rounded-md p-1.5 text-[var(--ui-text-muted)] hover:bg-[var(--ui-surface-hover)] hover:text-[var(--ui-text)] transition-colors cursor-pointer"
        >
          <UiIcon name="close" size={14} />
        </button>
      )}
    </div>
  );
});

export interface ProgressBarProps {
  value: number;
  color?: string;
  size?: 'xs' | 'sm' | 'md';
  opacity?: number;
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
}

const PROGRESS_HEIGHT: Record<NonNullable<ProgressBarProps['size']>, string> = {
  xs: 'h-[5px]',
  sm: 'h-1.5',
  md: 'h-2',
};

/**
 * Shared proportional progress / share bar (`20%` fills exactly `20%` of track width).
 */
export function ProgressBar({
  value,
  color = 'var(--ui-accent)',
  size = 'xs',
  opacity = 1,
  vars,
  className,
  style,
}: ProgressBarProps) {
  const clamped = Number.isFinite(value) ? Math.max(0, Math.min(100, value)) : 0;

  return (
    <span
      style={resolveUiStyle(vars, style)}
      className={cx(
        'block w-full overflow-hidden rounded-full bg-[var(--ui-surface-subtle)]',
        PROGRESS_HEIGHT[size],
        className
      )}
    >
      <span
        style={{
          width: `${clamped}%`,
          backgroundColor: color,
          opacity,
          transition: 'width 260ms ease-out, background-color 220ms ease',
        }}
        className="block h-full rounded-full"
      />
    </span>
  );
}

export interface SurfaceCardProps {
  as?: 'div' | 'section';
  padding?: 'none' | 'sm' | 'md' | 'lg';
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
  children: ReactNode;
}

const CARD_PADDING: Record<NonNullable<SurfaceCardProps['padding']>, string> = {
  none: '',
  sm: 'p-4',
  md: 'p-5',
  lg: 'p-6',
};

export function SurfaceCard({
  as = 'section',
  padding = 'md',
  vars,
  className,
  style,
  children,
}: SurfaceCardProps) {
  const Tag = as;
  return (
    <Tag
      style={resolveUiStyle(vars, style)}
      className={cx(
        'rounded-[var(--ui-radius-card)] border border-[var(--ui-border)] bg-[var(--ui-surface)] shadow-[var(--ui-shadow-card)]',
        CARD_PADDING[padding],
        className
      )}
    >
      {children}
    </Tag>
  );
}
