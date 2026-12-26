import type { Transition } from 'motion/react';

export type UiMotionPreset = 'snappy' | 'smooth' | 'gentle' | 'none';

export const UI_EASE = {
  expoOut: [0.22, 1, 0.36, 1] as [number, number, number, number],
  smooth: [0.25, 0.1, 0.25, 1] as [number, number, number, number],
} as const;

export const UI_DURATION = {
  instant: 0.1,
  fast: 0.15,
  popover: 0.17,
  normal: 0.2,
  collapse: 0.22,
  chart: 0.34,
} as const;

export const UI_SPRING = {
  snappy: { type: 'spring' as const, stiffness: 480, damping: 32 },
  pill: { type: 'spring' as const, stiffness: 430, damping: 34 },
  sidebarPill: { type: 'spring' as const, stiffness: 420, damping: 34 },
  hover: { type: 'spring' as const, stiffness: 520, damping: 38 },
  switchThumb: { type: 'spring' as const, stiffness: 560, damping: 34, mass: 0.8 },
  check: { type: 'spring' as const, stiffness: 520, damping: 30 },
  tooltip: { type: 'spring' as const, stiffness: 460, damping: 36 },
  donutSlice: { stiffness: 420, damping: 22, mass: 0.65 },
} as const;

export interface UiMotionConfig {
  duration: number;
  ease: [number, number, number, number];
  spring: Transition;
  tapScale: number | undefined;
  staggerStep: number;
  disabled: boolean;
}

export interface UiMotionOverrides {
  duration?: number;
  ease?: [number, number, number, number];
  stiffness?: number;
  damping?: number;
  mass?: number;
  tapScale?: number;
  staggerStep?: number;
  disabled?: boolean;
}

const PRESET_CONFIGS: Record<UiMotionPreset, UiMotionConfig> = {
  snappy: {
    duration: UI_DURATION.popover,
    ease: UI_EASE.expoOut,
    spring: UI_SPRING.snappy,
    tapScale: 0.975,
    staggerStep: 0.022,
    disabled: false,
  },
  smooth: {
    duration: UI_DURATION.normal,
    ease: UI_EASE.expoOut,
    spring: UI_SPRING.pill,
    tapScale: 0.985,
    staggerStep: 0.028,
    disabled: false,
  },
  gentle: {
    duration: 0.26,
    ease: UI_EASE.smooth,
    spring: { type: 'spring', stiffness: 320, damping: 30 },
    tapScale: 0.99,
    staggerStep: 0.035,
    disabled: false,
  },
  none: {
    duration: 0,
    ease: UI_EASE.expoOut,
    spring: { duration: 0 },
    tapScale: undefined,
    staggerStep: 0,
    disabled: true,
  },
};

/**
 * Resolves a named motion preset + optional per-page/per-component overrides
 * into concrete transition values.
 */
export function resolveMotion(
  preset: UiMotionPreset = 'snappy',
  overrides?: UiMotionOverrides
): UiMotionConfig {
  const base = PRESET_CONFIGS[preset] ?? PRESET_CONFIGS.snappy;
  if (!overrides) return base;

  const disabled = overrides.disabled ?? base.disabled;
  if (disabled) {
    return {
      ...PRESET_CONFIGS.none,
      disabled: true,
    };
  }

  const hasSpringOverride =
    overrides.stiffness !== undefined ||
    overrides.damping !== undefined ||
    overrides.mass !== undefined;

  const spring: Transition = hasSpringOverride
    ? {
        type: 'spring',
        stiffness:
          overrides.stiffness ??
          ('stiffness' in base.spring && typeof base.spring.stiffness === 'number'
            ? base.spring.stiffness
            : 480),
        damping:
          overrides.damping ??
          ('damping' in base.spring && typeof base.spring.damping === 'number'
            ? base.spring.damping
            : 32),
        ...(overrides.mass !== undefined ? { mass: overrides.mass } : {}),
      }
    : base.spring;

  return {
    duration: overrides.duration ?? base.duration,
    ease: overrides.ease ?? base.ease,
    spring,
    tapScale: overrides.tapScale ?? base.tapScale,
    staggerStep: overrides.staggerStep ?? base.staggerStep,
    disabled: false,
  };
}
