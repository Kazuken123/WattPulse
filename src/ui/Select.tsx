import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
} from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { findTypeaheadIndex, nextDropdownIndex } from '../lib/dropdownNavigation';
import { IconBadge, renderUiIcon, UiIcon, type UiIconProp } from './icons';
import {
  resolveMotion,
  UI_SPRING,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { PresenceSwap } from './MotionPrimitives';
import { Popover } from './Popover';
import { cx, resolveUiStyle, type UiVars } from './tokens';

export interface SelectOption<T extends string | number> {
  value: T;
  label: string;
  description?: string;
  icon?: UiIconProp;
  color?: string;
  badge?: ReactNode;
  disabled?: boolean;
}

export type SelectSize = 'xs' | 'sm' | 'md';
export type SelectTriggerVariant = 'field' | 'subtle' | 'ghost' | 'pill';
export type SelectOptionLayout = 'compact' | 'rich';

export interface SelectProps<T extends string | number> {
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  allowReselect?: boolean;
  ariaLabel?: string;
  title?: string;
  disabled?: boolean;
  busy?: boolean;
  align?: 'left' | 'right';
  size?: SelectSize;
  triggerVariant?: SelectTriggerVariant;
  optionLayout?: SelectOptionLayout;
  popoverWidth?: number | string;
  popoverMaxWidth?: number;
  maxHeight?: number;
  matchTriggerWidth?: boolean;
  header?: ReactNode;
  headerBadge?: ReactNode;
  footer?: ReactNode;
  showSelectedIcon?: boolean;
  animateTriggerValue?: boolean;
  staggerOptions?: boolean;
  triggerKey?: string | number;
  renderTriggerValue?: (
    selected: SelectOption<T> | undefined,
    state: { open: boolean }
  ) => ReactNode;
  renderOption?: (
    option: SelectOption<T>,
    state: { selected: boolean; highlighted: boolean; index: number }
  ) => ReactNode;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  className?: string;
  triggerClassName?: string;
  popoverClassName?: string;
  style?: CSSProperties;
}

const TRIGGER_SIZE_CLASSES: Record<SelectSize, string> = {
  xs: 'h-[28px] gap-1.5 rounded-[var(--ui-radius-sm)] px-2 text-[12px]',
  sm: 'h-[32px] gap-2 rounded-[var(--ui-radius-sm)] px-2.5 text-[12.5px]',
  md: 'min-h-[36px] gap-2.5 rounded-[var(--ui-radius-sm)] px-3 py-2 text-[13px]',
};

const TRIGGER_VARIANT_CLASSES: Record<
  SelectTriggerVariant,
  { closed: string; open: string }
> = {
  field: {
    closed:
      'border-[var(--ui-border-strong)] bg-[var(--ui-surface-elevated)] hover:bg-[var(--ui-surface-hover)]',
    open: 'border-[var(--ui-accent)] bg-[var(--ui-surface-elevated)]',
  },
  subtle: {
    closed:
      'border-[var(--ui-border)] bg-[var(--ui-surface-subtle)] hover:border-[var(--ui-border-strong)] hover:bg-[var(--ui-surface-hover)]',
    open: 'border-[var(--ui-border-strong)] bg-[var(--ui-surface-hover)]',
  },
  ghost: {
    closed: 'border-transparent bg-transparent hover:bg-[var(--ui-surface-hover)]',
    open: 'border-[var(--ui-border-strong)] bg-[var(--ui-surface-hover)]',
  },
  pill: {
    closed:
      'rounded-full border-[var(--ui-border)] bg-[var(--ui-surface)] hover:border-[var(--ui-border-strong)] hover:bg-[var(--ui-surface-hover)]',
    open: 'rounded-full border-[var(--ui-accent)] bg-[var(--ui-surface-hover)]',
  },
};

/**
 * Unified, inheritable Select / Listbox Dropdown component.
 * Powers PowerModeMenu, AppCategorySelector, Settings dropdowns, and Hardware dropdowns
 * with identical Portal positioning, keyboard navigation, Vietnamese typeahead,
 * spring hover highlight, spring checkmark, and customizable `--ui-*` variables.
 */
/**
 * Determines whether selecting an option should invoke `onChange`.
 * Normally ignores re-selecting the current value unless `allowReselect` is enabled
 * (e.g. re-selecting the saved Power Mode to cancel Auto-Boost).
 */
export function shouldCommitSelectOption<T extends string | number>(
  optionValue: T,
  currentValue: T,
  allowReselect = false
): boolean {
  return allowReselect || optionValue !== currentValue;
}

export function Select<T extends string | number>({
  value,
  options,
  onChange,
  allowReselect = false,
  ariaLabel,
  title,
  disabled = false,
  busy = false,
  align = 'left',
  size = 'md',
  triggerVariant = 'field',
  optionLayout = 'compact',
  popoverWidth,
  popoverMaxWidth = 300,
  maxHeight = 264,
  matchTriggerWidth = true,
  header,
  headerBadge,
  footer,
  showSelectedIcon = true,
  animateTriggerValue = false,
  staggerOptions,
  triggerKey,
  renderTriggerValue,
  renderOption,
  motionPreset = 'snappy',
  motionOverrides,
  vars,
  className,
  triggerClassName,
  popoverClassName,
  style,
}: SelectProps<T>) {
  const [open, setOpen] = useState(false);
  const [highlightedIndex, setHighlightedIndex] = useState<number>(-1);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const typeaheadRef = useRef<{ buffer: string; timer: ReturnType<typeof setTimeout> | null }>({
    buffer: '',
    timer: null,
  });
  const listboxId = useId();
  const m = resolveMotion(motionPreset, motionOverrides);

  const selectedIndex = useMemo(
    () => Math.max(0, options.findIndex((opt) => opt.value === value)),
    [options, value]
  );
  const selectedOption = options[selectedIndex] ?? options[0];
  const labels = useMemo(() => options.map((opt) => opt.label), [options]);
  const shouldStagger =
    !m.disabled && (staggerOptions ?? (optionLayout === 'rich' || options.length <= 8));

  const closeMenu = useCallback((returnFocus = false) => {
    setOpen(false);
    setHighlightedIndex(-1);
    if (returnFocus) triggerRef.current?.focus({ preventScroll: true });
  }, []);

  const openMenu = useCallback(
    (initialIndex?: number) => {
      if (disabled || options.length === 0) return;
      setHighlightedIndex(initialIndex ?? selectedIndex);
      setOpen(true);
    },
    [disabled, options.length, selectedIndex]
  );

  const commitOption = useCallback(
    (opt: SelectOption<T>) => {
      if (opt.disabled) return;
      closeMenu(true);
      if (shouldCommitSelectOption(opt.value, value, allowReselect)) onChange(opt.value);
    },
    [allowReselect, closeMenu, onChange, value]
  );

  useEffect(() => {
    if (disabled && open) closeMenu(false);
  }, [disabled, open, closeMenu]);

  useEffect(() => {
    return () => {
      if (typeaheadRef.current.timer) clearTimeout(typeaheadRef.current.timer);
    };
  }, []);

  useEffect(() => {
    if (!open || highlightedIndex < 0) return;
    const item = listRef.current?.querySelector<HTMLElement>(
      `[data-option-index="${highlightedIndex}"]`
    );
    item?.scrollIntoView({ block: 'nearest' });
  }, [open, highlightedIndex]);

  const stepIndex = (from: number, direction: 'next' | 'prev' | 'first' | 'last') => {
    if (options.length === 0) return -1;
    let candidate = nextDropdownIndex(from, options.length, direction);
    for (let i = 0; i < options.length; i++) {
      if (!options[candidate]?.disabled) return candidate;
      const stepDir = direction === 'prev' || direction === 'last' ? 'prev' : 'next';
      candidate = nextDropdownIndex(candidate, options.length, stepDir);
    }
    return -1;
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => {
    if (disabled) return;

    if (!open) {
      if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        openMenu(selectedIndex);
      } else if (event.key === 'ArrowUp') {
        event.preventDefault();
        openMenu(stepIndex(options.length, 'last'));
      }
      return;
    }

    switch (event.key) {
      case 'ArrowDown': {
        event.preventDefault();
        const base = highlightedIndex >= 0 ? highlightedIndex : selectedIndex;
        setHighlightedIndex(stepIndex(base, 'next'));
        return;
      }
      case 'ArrowUp': {
        event.preventDefault();
        const base = highlightedIndex >= 0 ? highlightedIndex : selectedIndex;
        setHighlightedIndex(stepIndex(base, 'prev'));
        return;
      }
      case 'Home': {
        event.preventDefault();
        setHighlightedIndex(stepIndex(highlightedIndex, 'first'));
        return;
      }
      case 'End': {
        event.preventDefault();
        setHighlightedIndex(stepIndex(highlightedIndex, 'last'));
        return;
      }
      case 'Enter':
      case ' ': {
        event.preventDefault();
        const idx = highlightedIndex >= 0 ? highlightedIndex : selectedIndex;
        const target = options[idx];
        if (target && !target.disabled) commitOption(target);
        return;
      }
      case 'Tab': {
        closeMenu(false);
        return;
      }
      default: {
        if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
          const state = typeaheadRef.current;
          state.buffer += event.key;
          if (state.timer) clearTimeout(state.timer);
          state.timer = setTimeout(() => {
            state.buffer = '';
          }, 550);

          const base = highlightedIndex >= 0 ? highlightedIndex : selectedIndex;
          const match = findTypeaheadIndex(labels, state.buffer, base);
          if (match >= 0 && !options[match]?.disabled) {
            event.preventDefault();
            setHighlightedIndex(match);
          }
        }
      }
    }
  };

  const activeDescendantId =
    open && highlightedIndex >= 0 ? `${listboxId}-opt-${highlightedIndex}` : undefined;
  const variantStyles = TRIGGER_VARIANT_CLASSES[triggerVariant];
  const estimatedRowHeight = optionLayout === 'rich' ? 54 : 34;
  const estimatedHeight = Math.min(
    maxHeight,
    options.length * estimatedRowHeight + (header ? 32 : 0) + (footer ? 36 : 0) + 16
  );

  const defaultTriggerContent = (
    <span className="inline-flex min-w-0 items-center gap-1.5">
      {showSelectedIcon && selectedOption?.icon ? (
        renderUiIcon(selectedOption.icon, {
          size: size === 'xs' ? 13 : 15,
          weight: 'fill',
          color: selectedOption.color ?? 'var(--ui-accent)',
        })
      ) : showSelectedIcon && selectedOption?.color ? (
        <span
          className="size-2 shrink-0 rounded-full"
          style={{ backgroundColor: selectedOption.color }}
        />
      ) : null}
      <span className="truncate whitespace-nowrap">{selectedOption?.label ?? ''}</span>
    </span>
  );

  const triggerValueNode = renderTriggerValue
    ? renderTriggerValue(selectedOption, { open })
    : defaultTriggerContent;

  return (
    <div
      style={resolveUiStyle(vars, style)}
      className={cx('relative inline-flex min-w-0', className)}
    >
      <motion.button
        ref={triggerRef}
        type="button"
        disabled={disabled}
        whileTap={disabled || m.disabled ? undefined : { scale: m.tapScale ?? 0.98 }}
        transition={{ duration: 0.1 }}
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listboxId : undefined}
        aria-activedescendant={activeDescendantId}
        title={title}
        onClick={() => (open ? closeMenu(false) : openMenu(selectedIndex))}
        onKeyDown={handleKeyDown}
        className={cx(
          'flex w-full min-w-0 items-center justify-between border font-medium text-[var(--ui-text)] transition-[background-color,border-color,color,opacity] duration-150 cursor-pointer disabled:opacity-60',
          TRIGGER_SIZE_CLASSES[size],
          open ? variantStyles.open : variantStyles.closed,
          busy && 'opacity-65',
          triggerClassName
        )}
      >
        {animateTriggerValue ? (
          <PresenceSwap
            swapKey={triggerKey ?? String(selectedOption?.value ?? '')}
            motionPreset={motionPreset}
            className="min-w-0 flex-1"
          >
            {triggerValueNode}
          </PresenceSwap>
        ) : (
          <span className="inline-flex min-w-0 flex-1 items-center">{triggerValueNode}</span>
        )}

        <UiIcon
          name="caret.down"
          size={size === 'xs' ? 11 : 12}
          weight="bold"
          rotate={m.disabled ? undefined : open ? 180 : 0}
          className={cx(
            'text-[var(--ui-text-subtle)]',
            m.disabled && open && 'rotate-180'
          )}
        />
      </motion.button>

      <Popover
        open={open}
        anchorRef={triggerRef}
        contentRef={listRef}
        onClose={closeMenu}
        id={listboxId}
        role="listbox"
        ariaLabel={ariaLabel ? `Danh sách ${ariaLabel.toLowerCase()}` : undefined}
        align={align}
        offset={optionLayout === 'rich' ? 7 : 6}
        width={popoverWidth}
        estimatedWidth={
          typeof popoverWidth === 'number'
            ? popoverWidth
            : optionLayout === 'rich'
              ? 298
              : 210
        }
        estimatedHeight={estimatedHeight}
        maxWidth={popoverMaxWidth}
        maxHeight={maxHeight}
        matchTriggerWidth={matchTriggerWidth}
        motionPreset={motionPreset}
        motionOverrides={motionOverrides}
        vars={vars}
        onMouseLeave={() => setHighlightedIndex(-1)}
        className={popoverClassName}
      >
        {(header || headerBadge) && (
          <div className="flex items-center justify-between gap-2 px-2.5 pt-1 pb-1.5 text-[11px] font-semibold text-[var(--ui-text-subtle)]">
            <span className="truncate">{header}</span>
            {headerBadge}
          </div>
        )}

        <div className={cx('space-y-0.5 isolate', options.length > 6 && 'pr-0.5')}>
          {options.map((opt, idx) => {
            const isSelected = opt.value === value;
            const isHighlighted = idx === highlightedIndex;
            const optionAccent = opt.color ?? 'var(--ui-accent)';

            if (renderOption) {
              return (
                <div
                  key={String(opt.value)}
                  id={`${listboxId}-opt-${idx}`}
                  data-option-index={idx}
                  role="option"
                  aria-selected={isSelected}
                  aria-disabled={opt.disabled || undefined}
                  onMouseDown={(event) => event.preventDefault()}
                  onMouseEnter={() => !opt.disabled && setHighlightedIndex(idx)}
                  onClick={() => commitOption(opt)}
                >
                  {renderOption(opt, { selected: isSelected, highlighted: isHighlighted, index: idx })}
                </div>
              );
            }

            if (optionLayout === 'rich') {
              return (
                <motion.button
                  key={String(opt.value)}
                  id={`${listboxId}-opt-${idx}`}
                  data-option-index={idx}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  disabled={opt.disabled}
                  tabIndex={-1}
                  initial={shouldStagger ? { opacity: 0, y: -4 } : false}
                  animate={{ opacity: 1, y: 0 }}
                  transition={
                    shouldStagger
                      ? { duration: 0.15, delay: idx * m.staggerStep, ease: m.ease }
                      : { duration: 0 }
                  }
                  whileTap={opt.disabled || m.disabled ? undefined : { scale: 0.985 }}
                  onMouseDown={(event) => event.preventDefault()}
                  onMouseEnter={() => !opt.disabled && setHighlightedIndex(idx)}
                  onClick={() => commitOption(opt)}
                  style={
                    isSelected
                      ? {
                          background: `color-mix(in srgb, ${optionAccent} 11%, transparent)`,
                          borderColor: `color-mix(in srgb, ${optionAccent} 30%, transparent)`,
                        }
                      : undefined
                  }
                  className={cx(
                    'relative z-10 flex w-full items-center gap-2.5 rounded-[9px] border px-2 py-2 text-left transition-colors duration-120 cursor-pointer disabled:opacity-45',
                    !isSelected && 'border-transparent'
                  )}
                >
                  {isHighlighted && (
                    <motion.span
                      layoutId={`${listboxId}-hover`}
                      transition={UI_SPRING.hover}
                      className="absolute inset-0 -z-10 rounded-[9px] bg-[var(--ui-surface-hover)]"
                    />
                  )}

                  {opt.icon && (
                    <IconBadge
                      icon={opt.icon}
                      accent={optionAccent}
                      size="md"
                      active={isSelected}
                    />
                  )}

                  <span className="min-w-0 flex-1">
                    <span className="block text-[13px] font-semibold leading-tight text-[var(--ui-text)]">
                      {opt.label}
                    </span>
                    {opt.description && (
                      <span className="mt-0.5 block truncate text-[11px] leading-snug text-[var(--ui-text-muted)]">
                        {opt.description}
                      </span>
                    )}
                  </span>

                  {opt.badge}

                  <span className="flex w-5 shrink-0 items-center justify-center">
                    <AnimatePresence initial={false}>
                      {isSelected && (
                        <motion.span
                          initial={m.disabled ? false : { scale: 0.45, opacity: 0 }}
                          animate={{ scale: 1, opacity: 1 }}
                          exit={m.disabled ? undefined : { scale: 0.45, opacity: 0 }}
                          transition={UI_SPRING.check}
                          style={{ color: optionAccent }}
                        >
                          <UiIcon name="check" size={15} weight="bold" />
                        </motion.span>
                      )}
                    </AnimatePresence>
                  </span>
                </motion.button>
              );
            }

            return (
              <motion.button
                key={String(opt.value)}
                id={`${listboxId}-opt-${idx}`}
                data-option-index={idx}
                type="button"
                role="option"
                aria-selected={isSelected}
                disabled={opt.disabled}
                tabIndex={-1}
                initial={shouldStagger ? { opacity: 0, y: -3 } : false}
                animate={{ opacity: 1, y: 0 }}
                transition={
                  shouldStagger
                    ? { duration: 0.13, delay: idx * Math.min(m.staggerStep, 0.018), ease: m.ease }
                    : { duration: 0 }
                }
                whileTap={opt.disabled || m.disabled ? undefined : { scale: 0.988 }}
                onMouseDown={(event) => event.preventDefault()}
                onMouseEnter={() => !opt.disabled && setHighlightedIndex(idx)}
                onClick={() => commitOption(opt)}
                style={
                  isSelected
                    ? {
                        background: `color-mix(in srgb, ${optionAccent} 12%, transparent)`,
                        borderColor: `color-mix(in srgb, ${optionAccent} 28%, transparent)`,
                      }
                    : undefined
                }
                className={cx(
                  'relative z-10 flex w-full items-center justify-between gap-2.5 rounded-[var(--ui-radius-sm)] border px-2 py-1.5 text-left text-[12.5px] transition-colors duration-100 cursor-pointer whitespace-nowrap disabled:opacity-45',
                  isSelected
                    ? 'font-semibold text-[var(--ui-text)]'
                    : 'border-transparent font-medium text-[var(--ui-text)]'
                )}
              >
                {isHighlighted && (
                  <motion.span
                    layoutId={`${listboxId}-hover`}
                    transition={UI_SPRING.hover}
                    className="absolute inset-0 -z-10 rounded-[var(--ui-radius-sm)] bg-[var(--ui-surface-hover)]"
                  />
                )}

                <span className="inline-flex min-w-0 items-center gap-2">
                  {opt.icon ? (
                    <IconBadge
                      icon={opt.icon}
                      accent={optionAccent}
                      size="xs"
                      active={isSelected}
                    />
                  ) : opt.color ? (
                    <span
                      className="size-2 shrink-0 rounded-full"
                      style={{ backgroundColor: opt.color }}
                    />
                  ) : null}
                  <span
                    className="truncate"
                    style={isSelected && !opt.icon ? { color: optionAccent } : undefined}
                  >
                    {opt.label}
                  </span>
                </span>

                <span className="flex items-center gap-1.5 shrink-0">
                  {opt.badge}
                  <span className="flex w-4 shrink-0 items-center justify-center">
                    <AnimatePresence initial={false}>
                      {isSelected && (
                        <motion.span
                          initial={m.disabled ? false : { scale: 0.5, opacity: 0 }}
                          animate={{ scale: 1, opacity: 1 }}
                          exit={m.disabled ? undefined : { scale: 0.5, opacity: 0 }}
                          transition={UI_SPRING.check}
                          style={{ color: optionAccent }}
                        >
                          <UiIcon name="check" size={14} weight="bold" />
                        </motion.span>
                      )}
                    </AnimatePresence>
                  </span>
                </span>
              </motion.button>
            );
          })}
        </div>

        {footer && (
          <div className="mt-1.5 border-t border-[var(--ui-border)] pt-1.5">
            {footer}
          </div>
        )}
      </Popover>
    </div>
  );
}
