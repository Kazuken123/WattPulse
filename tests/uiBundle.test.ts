import { describe, expect, it } from 'vitest';
import {
  getAppCategoryIcon,
  getAppCategoryIconName,
  getHardwareIcon,
  getHardwareIconName,
  getPowerModeMeta,
  mergeUiProps,
  registerIcons,
  resolveIconComponent,
  resolveIconSize,
  resolveModalFocusTrapIndex,
  resolveMotion,
  resolveUiStyle,
  shouldCommitSelectOption,
  UI_EASE,
  UI_ICONS,
} from '../src/ui';

describe('UI bundle tokens, inheritance, motion & icons', () => {
  describe('resolveUiStyle', () => {
    it('maps typed UI tokens to --ui-* CSS variables and preserves arbitrary custom --* variables', () => {
      const style = resolveUiStyle(
        {
          accent: 'var(--accent-cost)',
          radiusLg: '16px',
          switchTrackOn: '#10b981',
          '--page-custom-gap': '14px',
          '--custom-opacity': 0.85,
        },
        { width: 280 }
      ) as Record<string, unknown>;

      expect(style).toMatchObject({
        '--ui-accent': 'var(--accent-cost)',
        '--ui-radius-lg': '16px',
        '--ui-switch-track-on': '#10b981',
        '--page-custom-gap': '14px',
        '--custom-opacity': 0.85,
        width: 280,
      });
    });

    it('returns undefined when neither vars nor extraStyle are provided', () => {
      expect(resolveUiStyle()).toBeUndefined();
    });
  });

  describe('mergeUiProps', () => {
    it('deep-merges vars, style, and className so specialized presets inherit and override cleanly', () => {
      interface SampleProps {
        size?: 'sm' | 'md';
        className?: string;
        vars?: Record<string, string | number | undefined>;
        style?: { minWidth?: number; opacity?: number };
      }

      const merged = mergeUiProps<SampleProps>(
        {
          size: 'sm',
          className: 'base-cls',
          vars: { accent: 'var(--accent-energy)', radiusSm: '8px', '--base-only': '1' },
          style: { minWidth: 120, opacity: 1 },
        },
        {
          className: 'page-cls',
          vars: { accent: 'var(--accent-cost)', '--page-extra': '2' },
          style: { minWidth: 200 },
        }
      );

      expect(merged.size).toBe('sm');
      expect(merged.className).toBe('base-cls page-cls');
      expect(merged.vars).toEqual({
        accent: 'var(--accent-cost)',
        radiusSm: '8px',
        '--base-only': '1',
        '--page-extra': '2',
      });
      expect(merged.style).toEqual({ minWidth: 200, opacity: 1 });
    });
  });

  describe('resolveMotion', () => {
    it('returns snappy defaults and applies per-page overrides cleanly', () => {
      const base = resolveMotion('snappy');
      expect(base.disabled).toBe(false);
      expect(base.ease).toEqual(UI_EASE.expoOut);

      const custom = resolveMotion('snappy', { duration: 0.25, stiffness: 600, damping: 40 });
      expect(custom.duration).toBe(0.25);
      expect(custom.spring).toEqual({ type: 'spring', stiffness: 600, damping: 40 });
    });

    it('disables animations completely for preset none or disabled override', () => {
      const none = resolveMotion('none');
      expect(none.disabled).toBe(true);
      expect(none.duration).toBe(0);
      expect(none.tapScale).toBeUndefined();

      const overridden = resolveMotion('smooth', { disabled: true });
      expect(overridden.disabled).toBe(true);
      expect(overridden.duration).toBe(0);
    });
  });

  describe('shared icon registry', () => {
    it('resolves power modes, app categories, and hardware subTypes consistently', () => {
      expect(getPowerModeMeta('freedom').iconName).toBe('mode.freedom');
      expect(getPowerModeMeta('eco').accentVar).toBe('var(--accent-cost)');

      expect(getAppCategoryIconName('game')).toBe('category.game');
      expect(getAppCategoryIcon('dev')).toBe(UI_ICONS['category.dev']);

      expect(getHardwareIconName('gpu')).toBe('hw.gpu');
      expect(getHardwareIcon('unknown-device')).toBe(UI_ICONS['hw.default']);
      expect(resolveIconSize('xs')).toBe(12);
      expect(resolveIconSize(22)).toBe(22);
    });

    it('supports runtime registration of custom icons', () => {
      const mockIcon = UI_ICONS['metric.energy'];
      registerIcons({ 'custom.bolt': mockIcon });
      expect(resolveIconComponent('custom.bolt')).toBe(mockIcon);
    });
  });

  describe('Select re-select & Modal focus trap', () => {
    it('allows re-selecting the active value only when allowReselect is true (Auto-Boost cancellation)', () => {
      expect(shouldCommitSelectOption('balanced', 'balanced', false)).toBe(false);
      expect(shouldCommitSelectOption('eco', 'balanced', false)).toBe(true);
      expect(shouldCommitSelectOption('balanced', 'balanced', true)).toBe(true);
    });

    it('wraps Tab and Shift+Tab focus cleanly inside Modal dialogs', () => {
      expect(resolveModalFocusTrapIndex(2, 3, false)).toBe(0);
      expect(resolveModalFocusTrapIndex(0, 3, true)).toBe(2);
      expect(resolveModalFocusTrapIndex(1, 3, false)).toBe(-1);
      expect(resolveModalFocusTrapIndex(-1, 3, false)).toBe(0);
      expect(resolveModalFocusTrapIndex(-1, 3, true)).toBe(2);
      expect(resolveModalFocusTrapIndex(0, 0, false)).toBe(-1);
    });
  });
});
