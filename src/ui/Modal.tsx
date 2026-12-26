import { useEffect, useId, useRef, type CSSProperties, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'motion/react';
import {
  resolveMotion,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { cx, resolveUiStyle, useInheritedUiVars, type UiVars } from './tokens';

export interface ModalProps {
  open: boolean;
  onClose: () => void;
  title: ReactNode;
  description?: ReactNode;
  footer?: ReactNode;
  width?: number;
  preventClose?: boolean;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
  children?: ReactNode;
}

const FOCUSABLE_SELECTOR = [
  'a[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  '[tabindex]:not([tabindex="-1"])',
].join(', ');

/**
 * Pure focus-trap cycling helper for Tab / Shift+Tab navigation inside a modal dialog.
 * Returns the next target index, or `-1` when focus does not need manual wrapping.
 */
export function resolveModalFocusTrapIndex(
  currentIndex: number,
  totalFocusable: number,
  shiftKey: boolean
): number {
  if (totalFocusable <= 0) return -1;
  if (currentIndex < 0) return shiftKey ? totalFocusable - 1 : 0;
  if (shiftKey && currentIndex === 0) return totalFocusable - 1;
  if (!shiftKey && currentIndex === totalFocusable - 1) return 0;
  return -1;
}

/**
 * Shared animated Modal dialog rendered via Portal with inherited `--ui-*` tokens,
 * Escape close, backdrop click close, focus trap, and accessible ARIA labelling.
 */
export function Modal({
  open,
  onClose,
  title,
  description,
  footer,
  width = 420,
  preventClose = false,
  motionPreset = 'smooth',
  motionOverrides,
  vars,
  className,
  style,
  children,
}: ModalProps) {
  const titleId = useId();
  const descId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  const inheritedVars = useInheritedUiVars(vars);
  const m = resolveMotion(motionPreset, motionOverrides);

  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  // Move focus into the dialog ONLY when `open` transitions from false -> true,
  // and restore focus to the previously active element when closed.
  // Keeping `onClose` out of deps prevents typing/re-renders from stealing focus!
  useEffect(() => {
    if (!open) return;
    const prevFocused = document.activeElement as HTMLElement | null;
    const raf = window.requestAnimationFrame(() => {
      const panel = panelRef.current;
      if (!panel) return;
      const initialTarget =
        panel.querySelector<HTMLElement>('[data-modal-initial-focus]:not([disabled])') ??
        panel.querySelector<HTMLElement>('[autofocus]:not([disabled])');
      if (initialTarget) {
        initialTarget.focus({ preventScroll: true });
      } else {
        panel.focus({ preventScroll: true });
      }
    });
    return () => {
      window.cancelAnimationFrame(raf);
      prevFocused?.focus?.({ preventScroll: true });
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !preventClose) {
        event.preventDefault();
        onCloseRef.current();
        return;
      }
      if (event.key === 'Tab') {
        const panel = panelRef.current;
        if (!panel) return;
        const focusables = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
          (el) => el.offsetParent !== null || el.getClientRects().length > 0
        );
        if (focusables.length === 0) {
          event.preventDefault();
          panel.focus({ preventScroll: true });
          return;
        }
        const active = document.activeElement as HTMLElement | null;
        const currentIdx = active ? focusables.indexOf(active) : -1;
        const nextIdx = resolveModalFocusTrapIndex(currentIdx, focusables.length, event.shiftKey);
        if (nextIdx >= 0) {
          event.preventDefault();
          focusables[nextIdx]?.focus({ preventScroll: true });
        }
      }
    };
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [open, preventClose]);

  if (typeof document === 'undefined') return null;

  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div
          initial={m.disabled ? false : { opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={m.disabled ? undefined : { opacity: 0 }}
          transition={{ duration: Math.min(m.duration, 0.18), ease: m.ease }}
          onClick={() => {
            if (!preventClose) onClose();
          }}
          style={resolveUiStyle(inheritedVars)}
          className="fixed inset-0 z-[140] flex items-center justify-center bg-black/50 p-4"
        >
          <motion.div
            ref={panelRef}
            role="dialog"
            aria-modal="true"
            aria-labelledby={titleId}
            aria-describedby={description ? descId : undefined}
            tabIndex={-1}
            initial={m.disabled ? false : { opacity: 0, y: 10, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={m.disabled ? undefined : { opacity: 0, y: 8, scale: 0.97 }}
            transition={{ duration: m.duration, ease: m.ease }}
            onClick={(event) => event.stopPropagation()}
            style={{
              width: `min(${width}px, calc(100vw - 32px))`,
              boxShadow: 'var(--ui-shadow-popover)',
              ...style,
            }}
            className={cx(
              'rounded-[16px] border border-[var(--ui-border-strong)] bg-[var(--ui-surface)] p-6 text-[var(--ui-text)] outline-none',
              className
            )}
          >
            <h2 id={titleId} className="text-[16px] font-semibold">
              {title}
            </h2>
            {description && (
              <p
                id={descId}
                className="mt-3 text-[13px] leading-relaxed text-[var(--ui-text-muted)]"
              >
                {description}
              </p>
            )}
            {children && <div className="mt-4">{children}</div>}
            {footer && <div className="mt-5 flex justify-end gap-2">{footer}</div>}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body
  );
}
