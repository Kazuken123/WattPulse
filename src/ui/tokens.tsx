import {
  createContext,
  forwardRef,
  useContext,
  useMemo,
  type ComponentType,
  type CSSProperties,
  type ReactNode,
} from 'react';

/**
 * Custom CSS variables supported natively by the WattPulse UI Bundle.
 * Every key maps to a `--ui-*` CSS custom property, AND arbitrary `--*` keys
 * can be added per page or per component directly in code.
 */
export interface UiTokenOverrides {
  accent?: string;
  accentSoft?: string;
  accentFill?: string;
  success?: string;
  successSoft?: string;
  warning?: string;
  warningSoft?: string;
  danger?: string;
  dangerSoft?: string;
  dangerFill?: string;
  surface?: string;
  surfaceElevated?: string;
  surfaceSubtle?: string;
  surfaceHover?: string;
  border?: string;
  borderStrong?: string;
  text?: string;
  textMuted?: string;
  textSubtle?: string;
  radiusXs?: string;
  radiusSm?: string;
  radiusMd?: string;
  radiusLg?: string;
  radiusCard?: string;
  shadowCard?: string;
  shadowPopover?: string;
  switchTrackOff?: string;
  switchTrackOn?: string;
  switchThumb?: string;
  popoverWidth?: string;
  popoverMaxWidth?: string;
  controlGap?: string;
}

export type CustomCssVars = Record<`--${string}`, string | number | undefined>;

export type UiVars = UiTokenOverrides & CustomCssVars;

const TOKEN_TO_CSS_VAR: Record<keyof UiTokenOverrides, `--${string}`> = {
  accent: '--ui-accent',
  accentSoft: '--ui-accent-soft',
  accentFill: '--ui-accent-fill',
  success: '--ui-success',
  successSoft: '--ui-success-soft',
  warning: '--ui-warning',
  warningSoft: '--ui-warning-soft',
  danger: '--ui-danger',
  dangerSoft: '--ui-danger-soft',
  dangerFill: '--ui-danger-fill',
  surface: '--ui-surface',
  surfaceElevated: '--ui-surface-elevated',
  surfaceSubtle: '--ui-surface-subtle',
  surfaceHover: '--ui-surface-hover',
  border: '--ui-border',
  borderStrong: '--ui-border-strong',
  text: '--ui-text',
  textMuted: '--ui-text-muted',
  textSubtle: '--ui-text-subtle',
  radiusXs: '--ui-radius-xs',
  radiusSm: '--ui-radius-sm',
  radiusMd: '--ui-radius-md',
  radiusLg: '--ui-radius-lg',
  radiusCard: '--ui-radius-card',
  shadowCard: '--ui-shadow-card',
  shadowPopover: '--ui-shadow-popover',
  switchTrackOff: '--ui-switch-track-off',
  switchTrackOn: '--ui-switch-track-on',
  switchThumb: '--ui-switch-thumb',
  popoverWidth: '--ui-popover-width',
  popoverMaxWidth: '--ui-popover-max-width',
  controlGap: '--ui-control-gap',
};

const UiVarsContext = createContext<UiVars | undefined>(undefined);

/**
 * Reads inherited UI variables from the nearest ancestor `<UiScope>`,
 * ensuring even portaled elements (Popover, Select menu, Modal) inherit page tokens.
 */
export function useInheritedUiVars(localVars?: UiVars): UiVars | undefined {
  const inherited = useContext(UiVarsContext);
  return useMemo(() => {
    if (!inherited) return localVars;
    if (!localVars) return inherited;
    return { ...inherited, ...localVars } as UiVars;
  }, [inherited, localVars]);
}

/**
 * Joins conditional class names cleanly without external dependencies.
 */
export function cx(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(' ');
}

/**
 * Merges `UiVars` (both typed tokens and arbitrary custom `--*` variables)
 * into an inline `CSSProperties` object suitable for React elements or Portals.
 */
export function resolveUiStyle(
  vars?: UiVars,
  extraStyle?: CSSProperties
): CSSProperties | undefined {
  if (!vars && !extraStyle) return undefined;

  const merged: Record<string, string | number | undefined> = {};
  if (vars) {
    for (const [key, raw] of Object.entries(vars)) {
      if (raw === undefined) continue;
      if (key.startsWith('--')) {
        merged[key] = raw;
      } else {
        const cssVar = TOKEN_TO_CSS_VAR[key as keyof UiTokenOverrides];
        if (cssVar) merged[cssVar] = raw;
      }
    }
  }

  return {
    ...(merged as CSSProperties),
    ...extraStyle,
  };
}

/**
 * Merges default bundle props with call-site overrides so specialized components
 * can inherit from base UI components while preserving `vars`, `className`, and `style`.
 */
export function mergeUiProps<
  T extends {
    vars?: UiVars;
    className?: string;
    style?: CSSProperties;
  },
>(defaults: Partial<T>, overrides: T): T {
  const vars =
    defaults.vars || overrides.vars
      ? ({ ...defaults.vars, ...overrides.vars } as UiVars)
      : undefined;
  const className = cx(defaults.className, overrides.className) || undefined;
  const style =
    defaults.style || overrides.style
      ? { ...defaults.style, ...overrides.style }
      : undefined;

  return {
    ...defaults,
    ...overrides,
    ...(vars !== undefined ? { vars } : {}),
    ...(className !== undefined ? { className } : {}),
    ...(style !== undefined ? { style } : {}),
  };
}

/**
 * Creates an inheritable UI component variant with pre-configured defaults (`vars`,
 * `size`, `variant`, `motionPreset`, `className`, etc.) that callers can further override.
 */
export function createUiPreset<
  P extends {
    vars?: UiVars;
    className?: string;
    style?: CSSProperties;
  },
>(BaseComponent: ComponentType<P>, defaults: Partial<P>): ComponentType<P> {
  const PresetComponent = (props: P) => {
    const merged = mergeUiProps(defaults, props);
    return <BaseComponent {...merged} />;
  };
  PresetComponent.displayName = `UiPreset(${BaseComponent.displayName || BaseComponent.name || 'Component'})`;
  return PresetComponent;
}

export interface UiScopeProps {
  vars?: UiVars;
  className?: string;
  style?: CSSProperties;
  as?: 'div' | 'section' | 'article';
  children: ReactNode;
}

/**
 * Cascades overridden or custom `--ui-*` CSS variables to all descendant UI bundle
 * components (including portaled popovers and modals) within a page, card, or section.
 */
export const UiScope = forwardRef<HTMLDivElement, UiScopeProps>(function UiScope(
  { vars, className, style, as = 'div', children },
  ref
) {
  const mergedVars = useInheritedUiVars(vars);
  const Tag = as;
  return (
    <UiVarsContext.Provider value={mergedVars}>
      <Tag ref={ref} className={className} style={resolveUiStyle(vars, style)}>
        {children}
      </Tag>
    </UiVarsContext.Provider>
  );
});
