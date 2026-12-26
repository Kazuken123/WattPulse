import type { CSSProperties, ReactNode } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  resolveMotion,
  UI_DURATION,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { cx, resolveUiStyle, type UiVars } from './tokens';
import { UiIcon } from './icons';

export interface PageTransitionProps {
  pageKey: string;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  className?: string;
  children: ReactNode;
}

export function PageTransition({
  pageKey,
  motionPreset = 'smooth',
  motionOverrides,
  className,
  children,
}: PageTransitionProps) {
  const m = resolveMotion(motionPreset, motionOverrides);
  return (
    <AnimatePresence mode="wait">
      <motion.div
        key={pageKey}
        initial={m.disabled ? false : { opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        exit={m.disabled ? undefined : { opacity: 0, y: -6 }}
        transition={{ duration: m.duration, ease: m.ease }}
        className={className}
      >
        {children}
      </motion.div>
    </AnimatePresence>
  );
}

export interface CollapsibleProps {
  open: boolean;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  className?: string;
  vars?: UiVars;
  style?: CSSProperties;
  children: ReactNode;
}

/**
 * Shared animated vertical accordion / reveal container used across
 * Hardware calibration rows, AppUsageList details, AppCategoryChart details, and inline forms.
 */
export function Collapsible({
  open,
  motionPreset = 'smooth',
  motionOverrides,
  className,
  vars,
  style,
  children,
}: CollapsibleProps) {
  const m = resolveMotion(motionPreset, {
    duration: UI_DURATION.collapse,
    ...motionOverrides,
  });

  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.div
          initial={m.disabled ? false : { opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: 'auto' }}
          exit={m.disabled ? undefined : { opacity: 0, height: 0 }}
          transition={{ duration: m.duration, ease: m.ease }}
          style={resolveUiStyle(vars, style)}
          className={cx('overflow-hidden', className)}
        >
          {children}
        </motion.div>
      )}
    </AnimatePresence>
  );
}

export interface PresenceSwapProps {
  swapKey: string | number;
  direction?: 'up' | 'down' | 'scale';
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  className?: string;
  children: ReactNode;
}

/**
 * Smooth micro-transition when swapping a compact label, icon, or readout in place.
 */
export function PresenceSwap({
  swapKey,
  direction = 'up',
  motionPreset = 'snappy',
  motionOverrides,
  className,
  children,
}: PresenceSwapProps) {
  const m = resolveMotion(motionPreset, {
    duration: UI_DURATION.fast,
    ...motionOverrides,
  });
  const enterY = direction === 'up' ? 4 : direction === 'down' ? -4 : 0;
  const exitY = direction === 'up' ? -4 : direction === 'down' ? 4 : 0;

  return (
    <AnimatePresence mode="wait" initial={false}>
      <motion.span
        key={swapKey}
        initial={m.disabled ? false : { opacity: 0, y: enterY, scale: 0.95 }}
        animate={{ opacity: 1, y: 0, scale: 1 }}
        exit={m.disabled ? undefined : { opacity: 0, y: exitY, scale: 0.95 }}
        transition={{ duration: m.duration, ease: m.ease }}
        className={cx('inline-flex items-center', className)}
      >
        {children}
      </motion.span>
    </AnimatePresence>
  );
}

export interface NoticeBannerProps {
  visible: boolean;
  tone?: 'info' | 'success' | 'warning' | 'danger';
  role?: 'status' | 'alert';
  onDismiss?: () => void;
  action?: ReactNode;
  motionPreset?: UiMotionPreset;
  vars?: UiVars;
  className?: string;
  children: ReactNode;
}

const NOTICE_TONE_ACCENT: Record<NonNullable<NoticeBannerProps['tone']>, string> = {
  info: 'var(--cat-display)',
  success: 'var(--ui-success, var(--accent-cost))',
  warning: 'var(--ui-warning, var(--accent-warn))',
  danger: 'var(--ui-danger, var(--accent-danger))',
};

/**
 * Shared animated notice/alert strip with tone-aware CSS custom properties.
 */
export function NoticeBanner({
  visible,
  tone = 'info',
  role = 'status',
  onDismiss,
  action,
  motionPreset = 'snappy',
  vars,
  className,
  children,
}: NoticeBannerProps) {
  const m = resolveMotion(motionPreset);
  const accent = NOTICE_TONE_ACCENT[tone];

  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          role={role}
          initial={m.disabled ? false : { opacity: 0, y: -6 }}
          animate={{ opacity: 1, y: 0 }}
          exit={m.disabled ? undefined : { opacity: 0, y: -6 }}
          transition={{ duration: m.duration, ease: m.ease }}
          style={resolveUiStyle(vars, {
            borderColor: `color-mix(in srgb, ${accent} 34%, transparent)`,
            background: `color-mix(in srgb, ${accent} 11%, var(--ui-surface))`,
          })}
          className={cx(
            'flex items-center justify-between gap-3 rounded-[var(--ui-radius-md)] border px-4 py-2.5 text-[12.5px] font-medium text-[var(--ui-text)]',
            className
          )}
        >
          <span className="min-w-0 flex-1">{children}</span>
          <span className="flex shrink-0 items-center gap-2">
            {action}
            {onDismiss && (
              <button
                type="button"
                aria-label="Đóng"
                title="Đóng"
                onClick={onDismiss}
                className="inline-flex h-6 w-6 items-center justify-center rounded-md text-[var(--ui-text-muted)] hover:bg-[var(--ui-surface-hover)] hover:text-[var(--ui-text)] transition-colors cursor-pointer"
              >
                <UiIcon name="close" size={14} weight="bold" />
              </button>
            )}
          </span>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
