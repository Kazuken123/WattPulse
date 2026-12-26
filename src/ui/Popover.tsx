import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, motion } from 'motion/react';
import {
  computeAnchoredPopoverCoords,
  type AnchoredPopoverCoords,
} from '../lib/dropdownNavigation';
import {
  resolveMotion,
  type UiMotionOverrides,
  type UiMotionPreset,
} from './motion';
import { cx, resolveUiStyle, useInheritedUiVars, type UiVars } from './tokens';

export interface PopoverProps {
  open: boolean;
  anchorRef: RefObject<HTMLElement | null>;
  onClose: (returnFocus?: boolean) => void;
  id?: string;
  role?: 'listbox' | 'menu' | 'dialog';
  ariaLabel?: string;
  align?: 'left' | 'right';
  offset?: number;
  margin?: number;
  estimatedWidth?: number;
  estimatedHeight?: number;
  matchTriggerWidth?: boolean;
  width?: number | string;
  maxWidth?: number;
  maxHeight?: number;
  motionPreset?: UiMotionPreset;
  motionOverrides?: UiMotionOverrides;
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
  contentRef?: RefObject<HTMLDivElement | null>;
  onMouseLeave?: () => void;
  children: ReactNode;
}

/**
 * Shared Portal-based Popover surface.
 * Handles viewport flip/clamp positioning, ancestor scroll tracking, outside-click,
 * focus-leave, Escape close, inherited `--ui-*` tokens, and unified Framer Motion reveal.
 */
export function Popover({
  open,
  anchorRef,
  onClose,
  id,
  role = 'dialog',
  ariaLabel,
  align = 'left',
  offset = 6,
  margin = 12,
  estimatedWidth = 220,
  estimatedHeight = 240,
  matchTriggerWidth = false,
  width,
  maxWidth = 340,
  maxHeight = 280,
  motionPreset = 'snappy',
  motionOverrides,
  vars,
  className,
  style,
  contentRef,
  onMouseLeave,
  children,
}: PopoverProps) {
  const internalRef = useRef<HTMLDivElement | null>(null);
  const resolvedRef = contentRef ?? internalRef;
  const inheritedVars = useInheritedUiVars(vars);
  const m = resolveMotion(motionPreset, motionOverrides);
  const [coords, setCoords] = useState<AnchoredPopoverCoords & { minWidth: number } | null>(null);
  const mounted = coords !== null;

  useLayoutEffect(() => {
    if (!open) {
      setCoords(null);
      return;
    }

    const updatePosition = () => {
      const anchor = anchorRef.current;
      if (!anchor) return;
      const box = anchor.getBoundingClientRect();
      // If anchor scrolled out of viewport completely, close cleanly instead of floating detached
      if (box.bottom < 0 || box.top > window.innerHeight) {
        onClose(false);
        return;
      }

      const measuredW = resolvedRef.current?.offsetWidth;
      const explicitW = typeof width === 'number' ? width : undefined;
      const popoverW =
        explicitW ??
        (measuredW && measuredW > 0
          ? measuredW
          : Math.max(matchTriggerWidth ? box.width : 0, estimatedWidth));

      const next = computeAnchoredPopoverCoords({
        triggerRect: {
          top: box.top,
          bottom: box.bottom,
          left: box.left,
          right: box.right,
          width: box.width,
        },
        viewport: {
          width: window.innerWidth,
          height: window.innerHeight,
          top: margin,
          bottom: window.innerHeight,
        },
        popoverWidth: Math.min(popoverW, maxWidth),
        estimatedHeight,
        align,
        offset,
        margin,
        maxCapHeight: maxHeight,
      });

      const minWidth = matchTriggerWidth ? Math.round(box.width) : 0;
      setCoords((prev) =>
        prev &&
        prev.side === next.side &&
        prev.top === next.top &&
        prev.bottom === next.bottom &&
        prev.left === next.left &&
        prev.maxHeight === next.maxHeight &&
        prev.minWidth === minWidth
          ? prev
          : { ...next, minWidth }
      );
    };

    updatePosition();
    window.addEventListener('resize', updatePosition);
    window.addEventListener('scroll', updatePosition, { capture: true, passive: true });
    return () => {
      window.removeEventListener('resize', updatePosition);
      window.removeEventListener('scroll', updatePosition, true);
    };
  }, [
    open,
    mounted,
    anchorRef,
    resolvedRef,
    align,
    offset,
    margin,
    estimatedWidth,
    estimatedHeight,
    matchTriggerWidth,
    width,
    maxWidth,
    maxHeight,
    onClose,
  ]);

  useEffect(() => {
    if (!open) return;

    const isInside = (target: EventTarget | null) => {
      if (!(target instanceof Node)) return false;
      return Boolean(
        anchorRef.current?.contains(target) || resolvedRef.current?.contains(target)
      );
    };

    const handlePointerDown = (event: PointerEvent) => {
      if (!isInside(event.target)) onClose(false);
    };
    const handleFocusIn = (event: FocusEvent) => {
      if (!isInside(event.target)) onClose(false);
    };
    const handleWindowBlur = () => onClose(false);
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose(true);
      }
    };

    document.addEventListener('pointerdown', handlePointerDown);
    document.addEventListener('focusin', handleFocusIn);
    document.addEventListener('keydown', handleKeyDown);
    window.addEventListener('blur', handleWindowBlur);
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown);
      document.removeEventListener('focusin', handleFocusIn);
      document.removeEventListener('keydown', handleKeyDown);
      window.removeEventListener('blur', handleWindowBlur);
    };
  }, [open, anchorRef, resolvedRef, onClose]);

  if (typeof document === 'undefined') return null;

  const flipUp = coords?.side === 'top';
  const yOffset = flipUp ? 6 : -6;
  const exitY = flipUp ? 4 : -4;

  return createPortal(
    <AnimatePresence>
      {open && coords && (
        <motion.div
          ref={resolvedRef}
          id={id}
          role={role}
          aria-label={ariaLabel}
          initial={m.disabled ? false : { opacity: 0, y: yOffset, scale: 0.96 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          exit={m.disabled ? undefined : { opacity: 0, y: exitY, scale: 0.97 }}
          transition={{ duration: m.duration, ease: m.ease }}
          onMouseLeave={onMouseLeave}
          style={resolveUiStyle(inheritedVars, {
            position: 'fixed',
            top: coords.top,
            bottom: coords.bottom,
            left: coords.left,
            minWidth: coords.minWidth || undefined,
            width: width ?? undefined,
            maxWidth: `min(${maxWidth}px, calc(100vw - ${margin * 2}px))`,
            maxHeight: coords.maxHeight,
            transformOrigin: coords.transformOrigin,
            boxShadow: 'var(--ui-shadow-popover)',
            ...style,
          })}
          className={cx(
            'z-[120] overflow-y-auto ios-scroll rounded-[var(--ui-radius-lg)] border border-[var(--ui-border-strong)] bg-[var(--ui-surface-elevated)] text-[var(--ui-text)] p-1.5',
            className
          )}
        >
          {children}
        </motion.div>
      )}
    </AnimatePresence>,
    document.body
  );
}
