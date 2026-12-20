export interface Point {
  x: number;
  y: number;
}

export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface Viewport {
  width: number;
  height: number;
}

export interface ToolbarPosition {
  x: number;
  y: number;
  inside: boolean;
}

export interface OverlayDisplay {
  id: string;
  index: number;
  virtualRect: Rect;
  scale: number;
  cssPerVirtual: number;
  pixelsPerVirtual: number;
  isPrimary: boolean;
}

export const DEFAULT_TOOLBAR_H = 40;
export const DEFAULT_GAP = 16;

/**
 * Computes the normalized bounding rectangle between two points.
 * Supports aspect ratio locking (1:1 square) when `square` is true.
 */
export function selectionRect(p1: Point, p2: Point, square: boolean = false): Rect {
  let left = Math.min(p1.x, p2.x);
  let top = Math.min(p1.y, p2.y);
  let width = Math.abs(p1.x - p2.x);
  let height = Math.abs(p1.y - p2.y);

  if (square) {
    const side = Math.max(width, height);
    width = side;
    height = side;
    if (p2.x < p1.x) left = p1.x - side;
    if (p2.y < p1.y) top = p1.y - side;
  }

  return { left, top, width, height };
}

/**
 * Computes responsive viewport-safe floating toolbar position.
 * Prioritizes rendering below selection, flips above when colliding with bottom,
 * and falls back to rendering inside selection if neither outside space fits.
 */
export function computeToolbarPosition(
  rect: Rect,
  viewport: Viewport,
  measuredToolbarWidth: number = 300,
  toolbarHeight: number = DEFAULT_TOOLBAR_H,
  gap: number = DEFAULT_GAP,
): ToolbarPosition {
  const vw = viewport.width;
  const vh = viewport.height;
  const tw = measuredToolbarWidth + gap;

  // Preferred: right-aligned with selection, clamped within viewport bounds
  const preferredX = rect.left + rect.width - tw + gap;
  const clampedX = Math.max(gap, Math.min(vw - tw, preferredX));

  // 1. Try below selection
  const belowY = rect.top + rect.height + gap;
  if (belowY + toolbarHeight + gap <= vh) {
    return { x: clampedX, y: belowY, inside: false };
  }

  // 2. Try above selection
  const aboveY = rect.top - toolbarHeight - gap;
  if (aboveY >= gap * 2) {
    return { x: clampedX, y: aboveY, inside: false };
  }

  // 3. Fallback: render inside the selection near bottom-right
  const insideX = Math.min(rect.left + rect.width - tw, vw - tw);
  const insideY = Math.min(rect.top + rect.height - toolbarHeight - gap, vh - toolbarHeight - gap);

  return {
    x: Math.max(gap, Math.min(vw - tw, Math.max(rect.left + gap, insideX))),
    y: Math.max(rect.top + gap, insideY),
    inside: true,
  };
}

/**
 * Offsets a selection rectangle by (dx, dy), optionally clamping inside viewport bounds.
 */
export function shiftRect(rect: Rect, dx: number, dy: number, viewport?: Viewport): Rect {
  let left = rect.left + dx;
  let top = rect.top + dy;
  const width = rect.width;
  const height = rect.height;

  if (viewport) {
    left = Math.max(0, Math.min(viewport.width - width, left));
    top = Math.max(0, Math.min(viewport.height - height, top));
  }

  return { left, top, width, height };
}

export type Corner = "nw" | "ne" | "sw" | "se";

/** The corner diagonally opposite `corner`, which stays fixed while the
 *  dragged corner follows the pointer. */
export function oppositeCorner(rect: Rect, corner: Corner): Point {
  const right = rect.left + rect.width;
  const bottom = rect.top + rect.height;
  switch (corner) {
    case "nw": return { x: right, y: bottom };
    case "ne": return { x: rect.left, y: bottom };
    case "sw": return { x: right, y: rect.top };
    case "se": return { x: rect.left, y: rect.top };
  }
}

function effectiveCssPerVirtual(display: OverlayDisplay): number {
  return Number.isFinite(display.cssPerVirtual) && display.cssPerVirtual > 0
    ? display.cssPerVirtual
    : 1;
}

export function localToVirtual(pt: Point, display: OverlayDisplay): Point {
  const k = effectiveCssPerVirtual(display);
  return {
    x: display.virtualRect.left + pt.x / k,
    y: display.virtualRect.top + pt.y / k,
  };
}

export function virtualToLocalPoint(pt: Point, display: OverlayDisplay): Point {
  const k = effectiveCssPerVirtual(display);
  return {
    x: (pt.x - display.virtualRect.left) * k,
    y: (pt.y - display.virtualRect.top) * k,
  };
}

export function virtualToLocalRect(rect: Rect, display: OverlayDisplay): Rect {
  const k = effectiveCssPerVirtual(display);
  return {
    left: (rect.left - display.virtualRect.left) * k,
    top: (rect.top - display.virtualRect.top) * k,
    width: rect.width * k,
    height: rect.height * k,
  };
}

export function intersectRect(a: Rect, b: Rect): Rect | null {
  const left = Math.max(a.left, b.left);
  const top = Math.max(a.top, b.top);
  const right = Math.min(a.left + a.width, b.left + b.width);
  const bottom = Math.min(a.top + a.height, b.top + b.height);
  if (right > left && bottom > top) {
    return { left, top, width: right - left, height: bottom - top };
  }
  return null;
}

export function displayAtVirtualPoint(
  pt: Point,
  displays: readonly OverlayDisplay[],
): OverlayDisplay | null {
  for (const d of displays) {
    const r = d.virtualRect;
    if (pt.x >= r.left && pt.x < r.left + r.width && pt.y >= r.top && pt.y < r.top + r.height) {
      return d;
    }
  }
  for (const d of displays) {
    const r = d.virtualRect;
    if (pt.x >= r.left && pt.x <= r.left + r.width && pt.y >= r.top && pt.y <= r.top + r.height) {
      return d;
    }
  }
  return null;
}

export function largestOverlapDisplay(
  rect: Rect,
  displays: readonly OverlayDisplay[],
): OverlayDisplay | null {
  let best: OverlayDisplay | null = null;
  let bestArea = 0;
  for (const d of displays) {
    const inter = intersectRect(rect, d.virtualRect);
    if (!inter) continue;
    const area = inter.width * inter.height;
    if (area > bestArea) {
      bestArea = area;
      best = d;
    }
  }
  return best;
}

export function resolveAnchorDisplayIndex(
  endPoint: Point | null,
  rect: Rect,
  displays: readonly OverlayDisplay[],
  fallbackIndex: number,
): number {
  if (endPoint) {
    const under = displayAtVirtualPoint(endPoint, displays);
    if (under && (intersectRect(rect, under.virtualRect) !== null || !largestOverlapDisplay(rect, displays))) {
      return under.index;
    }
  }
  return largestOverlapDisplay(rect, displays)?.index ?? fallbackIndex;
}

export function resolveBadgeDisplayIndex(
  rect: Rect,
  displays: readonly OverlayDisplay[],
  anchorIndex: number,
): number {
  const topLeftDisplay = displayAtVirtualPoint({ x: rect.left, y: rect.top }, displays);
  if (topLeftDisplay && intersectRect(rect, topLeftDisplay.virtualRect) !== null) {
    return topLeftDisplay.index;
  }
  return anchorIndex;
}

export function desktopBounds(displays: readonly OverlayDisplay[]): Rect {
  if (displays.length === 0) return { left: 0, top: 0, width: 0, height: 0 };
  let left = displays[0].virtualRect.left;
  let top = displays[0].virtualRect.top;
  let right = left + displays[0].virtualRect.width;
  let bottom = top + displays[0].virtualRect.height;
  for (let i = 1; i < displays.length; i++) {
    const r = displays[i].virtualRect;
    left = Math.min(left, r.left);
    top = Math.min(top, r.top);
    right = Math.max(right, r.left + r.width);
    bottom = Math.max(bottom, r.top + r.height);
  }
  return { left, top, width: Math.max(0, right - left), height: Math.max(0, bottom - top) };
}

export function clampVirtualShift(
  rect: Rect,
  dx: number,
  dy: number,
  displays: readonly OverlayDisplay[],
): Rect {
  if (displays.length === 0) {
    return shiftRect(rect, dx, dy);
  }
  if (displays.length === 1) {
    const d = displays[0].virtualRect;
    return {
      left: Math.max(d.left, Math.min(d.left + d.width - rect.width, rect.left + dx)),
      top: Math.max(d.top, Math.min(d.top + d.height - rect.height, rect.top + dy)),
      width: rect.width,
      height: rect.height,
    };
  }
  const bounds = desktopBounds(displays);
  const candidate: Rect = {
    left: Math.max(bounds.left, Math.min(bounds.left + bounds.width - rect.width, rect.left + dx)),
    top: Math.max(bounds.top, Math.min(bounds.top + bounds.height - rect.height, rect.top + dy)),
    width: rect.width,
    height: rect.height,
  };
  const touchesAny = displays.some((d) => intersectRect(candidate, d.virtualRect) !== null);
  return touchesAny ? candidate : rect;
}

export function computeOutputPixelSize(
  rect: Rect,
  displays: readonly OverlayDisplay[],
  fallbackScale = 1,
): { width: number; height: number } {
  let maxPpv = 0;
  for (const d of displays) {
    if (intersectRect(rect, d.virtualRect)) {
      const ppv = Number.isFinite(d.pixelsPerVirtual) && d.pixelsPerVirtual > 0 ? d.pixelsPerVirtual : 1;
      if (ppv > maxPpv) maxPpv = ppv;
    }
  }
  const scale = maxPpv > 0 ? maxPpv : Number.isFinite(fallbackScale) && fallbackScale > 0 ? fallbackScale : 1;
  return {
    width: Math.max(0, Math.round(rect.width * scale)),
    height: Math.max(0, Math.round(rect.height * scale)),
  };
}

export function computeAnchorToolbarPosition(
  virtualRect: Rect,
  anchorDisplay: OverlayDisplay,
  measuredToolbarWidth: number = 300,
  toolbarHeight: number = DEFAULT_TOOLBAR_H,
  gap: number = DEFAULT_GAP,
): ToolbarPosition {
  const clipped = intersectRect(virtualRect, anchorDisplay.virtualRect) ?? virtualRect;
  const localRect = virtualToLocalRect(clipped, anchorDisplay);
  const k = effectiveCssPerVirtual(anchorDisplay);
  const localViewport: Viewport = {
    width: anchorDisplay.virtualRect.width * k,
    height: anchorDisplay.virtualRect.height * k,
  };
  return computeToolbarPosition(localRect, localViewport, measuredToolbarWidth, toolbarHeight, gap);
}
