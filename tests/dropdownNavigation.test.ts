import { describe, expect, it } from 'vitest';
import {
  computeAnchoredPopoverCoords,
  computePopoverPlacement,
  findTypeaheadIndex,
  nextDropdownIndex,
} from '../src/lib/dropdownNavigation';

describe('dropdownNavigation', () => {
  describe('nextDropdownIndex', () => {
    it('moves forward and wraps around', () => {
      expect(nextDropdownIndex(0, 4, 'next')).toBe(1);
      expect(nextDropdownIndex(3, 4, 'next')).toBe(0);
      expect(nextDropdownIndex(-1, 4, 'next')).toBe(0);
    });

    it('moves backward and wraps around', () => {
      expect(nextDropdownIndex(2, 4, 'prev')).toBe(1);
      expect(nextDropdownIndex(0, 4, 'prev')).toBe(3);
      expect(nextDropdownIndex(-1, 4, 'prev')).toBe(3);
    });

    it('jumps to first and last items and handles empty lists', () => {
      expect(nextDropdownIndex(2, 4, 'first')).toBe(0);
      expect(nextDropdownIndex(1, 4, 'last')).toBe(3);
      expect(nextDropdownIndex(0, 0, 'next')).toBe(-1);
      expect(nextDropdownIndex(0, 0, 'last')).toBe(-1);
    });
  });

  describe('findTypeaheadIndex', () => {
    const modeLabels = ['Tự do', 'Cân bằng', 'Tiết kiệm', 'Siêu tiết kiệm'];

    it('matches Vietnamese labels ignoring diacritics and case', () => {
      expect(findTypeaheadIndex(modeLabels, 'c', 0)).toBe(1);
      expect(findTypeaheadIndex(modeLabels, 's', 0)).toBe(3);
      expect(findTypeaheadIndex(modeLabels, 'tiet', 0)).toBe(2);
    });

    it('cycles through multiple items starting with the same letter', () => {
      expect(findTypeaheadIndex(modeLabels, 't', 0)).toBe(2);
      expect(findTypeaheadIndex(modeLabels, 't', 2)).toBe(0);
    });

    it('returns -1 when nothing matches or query is empty', () => {
      expect(findTypeaheadIndex(modeLabels, 'z', 0)).toBe(-1);
      expect(findTypeaheadIndex(modeLabels, '   ', 0)).toBe(-1);
    });
  });

  describe('computePopoverPlacement', () => {
    it('opens below when there is sufficient space', () => {
      const result = computePopoverPlacement({
        triggerTop: 120,
        triggerBottom: 156,
        viewportTop: 50,
        viewportBottom: 700,
        estimatedHeight: 220,
      });
      expect(result.side).toBe('bottom');
      expect(result.maxHeight).toBe(240);
    });

    it('flips upward when space below is tight and above has more room', () => {
      const result = computePopoverPlacement({
        triggerTop: 580,
        triggerBottom: 616,
        viewportTop: 50,
        viewportBottom: 660,
        estimatedHeight: 220,
      });
      expect(result.side).toBe('top');
      expect(result.maxHeight).toBe(240);
    });

    it('clamps maxHeight cleanly in cramped containers', () => {
      const result = computePopoverPlacement({
        triggerTop: 180,
        triggerBottom: 212,
        viewportTop: 50,
        viewportBottom: 320,
        estimatedHeight: 240,
      });
      expect(result.side).toBe('top');
      expect(result.maxHeight).toBe(118);
    });
  });

  describe('computeAnchoredPopoverCoords', () => {
    it('anchors below and aligns right while clamping within viewport edges', () => {
      const coords = computeAnchoredPopoverCoords({
        triggerRect: { top: 100, bottom: 132, left: 820, right: 980, width: 160 },
        viewport: { width: 1000, height: 800 },
        popoverWidth: 240,
        estimatedHeight: 220,
        align: 'right',
        offset: 6,
        margin: 12,
      });
      expect(coords.side).toBe('bottom');
      expect(coords.top).toBe(138);
      expect(coords.bottom).toBeUndefined();
      expect(coords.left).toBe(740);
      expect(coords.transformOrigin).toBe('top right');
    });

    it('flips upward when near bottom of viewport and clamps left edge', () => {
      const coords = computeAnchoredPopoverCoords({
        triggerRect: { top: 680, bottom: 712, left: 20, right: 120, width: 100 },
        viewport: { width: 1000, height: 760 },
        popoverWidth: 240,
        estimatedHeight: 240,
        align: 'right',
        offset: 6,
        margin: 12,
      });
      expect(coords.side).toBe('top');
      expect(coords.bottom).toBe(86);
      expect(coords.top).toBeUndefined();
      expect(coords.left).toBe(12);
      expect(coords.transformOrigin).toBe('bottom right');
    });
  });
});
