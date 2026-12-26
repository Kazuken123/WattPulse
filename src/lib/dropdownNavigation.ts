export type DropdownNavAction = 'next' | 'prev' | 'first' | 'last';

export function nextDropdownIndex(
  currentIndex: number,
  count: number,
  action: DropdownNavAction
): number {
  if (count <= 0) return -1;
  switch (action) {
    case 'first':
      return 0;
    case 'last':
      return count - 1;
    case 'next':
      if (currentIndex < 0 || currentIndex >= count - 1) return 0;
      return currentIndex + 1;
    case 'prev':
      if (currentIndex <= 0 || currentIndex >= count) return count - 1;
      return currentIndex - 1;
  }
}

function normalizeSearchText(text: string): string {
  return text
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .toLowerCase()
    .trim();
}

export function findTypeaheadIndex(
  labels: readonly string[],
  rawQuery: string,
  currentIndex: number
): number {
  const query = normalizeSearchText(rawQuery);
  if (!query || labels.length === 0) return -1;

  const normalized = labels.map(normalizeSearchText);
  const start = currentIndex >= 0 && currentIndex < labels.length ? (currentIndex + 1) % labels.length : 0;

  for (let offset = 0; offset < labels.length; offset++) {
    const idx = (start + offset) % labels.length;
    if (normalized[idx].startsWith(query)) return idx;
  }

  for (let offset = 0; offset < labels.length; offset++) {
    const idx = (start + offset) % labels.length;
    if (normalized[idx].includes(query)) return idx;
  }

  return -1;
}

export interface PopoverPlacementInput {
  triggerTop: number;
  triggerBottom: number;
  viewportTop: number;
  viewportBottom: number;
  estimatedHeight: number;
  maxCapHeight?: number;
  margin?: number;
}

export interface PopoverPlacement {
  side: 'bottom' | 'top';
  maxHeight: number;
}

export function computePopoverPlacement({
  triggerTop,
  triggerBottom,
  viewportTop,
  viewportBottom,
  estimatedHeight,
  maxCapHeight = 240,
  margin = 12,
}: PopoverPlacementInput): PopoverPlacement {
  const spaceBelow = Math.max(0, viewportBottom - triggerBottom - margin);
  const spaceAbove = Math.max(0, triggerTop - viewportTop - margin);
  const flipUp = spaceBelow < estimatedHeight && spaceAbove > spaceBelow;
  const available = flipUp ? spaceAbove : spaceBelow;

  return {
    side: flipUp ? 'top' : 'bottom',
    maxHeight: Math.max(96, Math.min(maxCapHeight, Math.floor(available))),
  };
}

export interface AnchoredPopoverInput {
  triggerRect: {
    top: number;
    bottom: number;
    left: number;
    right: number;
    width: number;
  };
  viewport: {
    width: number;
    height: number;
    top?: number;
    bottom?: number;
  };
  popoverWidth: number;
  estimatedHeight: number;
  align?: 'left' | 'right';
  offset?: number;
  margin?: number;
  maxCapHeight?: number;
}

export interface AnchoredPopoverCoords {
  side: 'bottom' | 'top';
  top?: number;
  bottom?: number;
  left: number;
  maxHeight: number;
  transformOrigin: string;
}

/**
 * Computes fixed viewport coordinates for a portaled popover so it never clips
 * inside overflow-hidden accordions or scrollable containers and never overflows screen edges.
 */
export function computeAnchoredPopoverCoords({
  triggerRect,
  viewport,
  popoverWidth,
  estimatedHeight,
  align = 'left',
  offset = 6,
  margin = 12,
  maxCapHeight = 280,
}: AnchoredPopoverInput): AnchoredPopoverCoords {
  const viewportTop = viewport.top ?? margin;
  const viewportBottom = viewport.bottom ?? viewport.height;
  const placement = computePopoverPlacement({
    triggerTop: triggerRect.top,
    triggerBottom: triggerRect.bottom,
    viewportTop,
    viewportBottom,
    estimatedHeight: estimatedHeight + offset,
    maxCapHeight,
    margin,
  });

  const effectiveWidth = Math.min(
    Math.max(0, popoverWidth),
    Math.max(120, viewport.width - margin * 2)
  );
  const preferredLeft =
    align === 'right' ? triggerRect.right - effectiveWidth : triggerRect.left;
  const clampedLeft = Math.max(
    margin,
    Math.min(viewport.width - effectiveWidth - margin, preferredLeft)
  );

  const flipUp = placement.side === 'top';
  const maxHeight = Math.max(96, placement.maxHeight - offset);

  return {
    side: placement.side,
    ...(flipUp
      ? { bottom: Math.round(viewport.height - triggerRect.top + offset) }
      : { top: Math.round(triggerRect.bottom + offset) }),
    left: Math.round(clampedLeft),
    maxHeight,
    transformOrigin: `${flipUp ? 'bottom' : 'top'} ${align}`,
  };
}
