import { describe, expect, it } from "vitest";
import {
  clampVirtualShift,
  computeAnchorToolbarPosition,
  computeOutputPixelSize,
  computeToolbarPosition,
  desktopBounds,
  localToVirtual,
  oppositeCorner,
  resolveAnchorDisplayIndex,
  resolveBadgeDisplayIndex,
  selectionRect,
  shiftRect,
  virtualToLocalRect,
  type OverlayDisplay,
  type Point,
  type Rect,
  type Viewport,
} from "./geometry";

describe("Overlay Selection Geometry (selectionRect)", () => {
  it("computes rectangle when dragging from top-left to bottom-right", () => {
    const p1: Point = { x: 100, y: 150 };
    const p2: Point = { x: 300, y: 400 };
    const rect = selectionRect(p1, p2, false);

    expect(rect).toEqual({
      left: 100,
      top: 150,
      width: 200,
      height: 250,
    });
  });

  it("computes rectangle when dragging in reverse (bottom-right to top-left)", () => {
    const p1: Point = { x: 400, y: 500 };
    const p2: Point = { x: 150, y: 200 };
    const rect = selectionRect(p1, p2, false);

    expect(rect).toEqual({
      left: 150,
      top: 200,
      width: 250,
      height: 300,
    });
  });

  it("locks to 1:1 aspect ratio when square is true (wider width dominates)", () => {
    const p1: Point = { x: 100, y: 100 };
    const p2: Point = { x: 400, y: 200 }; // dx = 300, dy = 100
    const rect = selectionRect(p1, p2, true);

    expect(rect).toEqual({
      left: 100,
      top: 100,
      width: 300,
      height: 300,
    });
  });

  it("locks to 1:1 aspect ratio when square is true with negative coordinates", () => {
    const p1: Point = { x: 500, y: 500 };
    const p2: Point = { x: 300, y: 450 }; // dx = 200, dy = 50 -> side = 200
    const rect = selectionRect(p1, p2, true);

    expect(rect).toEqual({
      left: 300,
      top: 300,
      width: 200,
      height: 200,
    });
  });
});

describe("Responsive Toolbar Positioning (computeToolbarPosition)", () => {
  const viewport: Viewport = { width: 1920, height: 1080 };
  const toolbarWidth = 320;
  const toolbarHeight = 40;
  const gap = 16;

  it("places toolbar below selection when there is sufficient viewport space", () => {
    const rect: Rect = { left: 400, top: 200, width: 600, height: 400 };
    const pos = computeToolbarPosition(rect, viewport, toolbarWidth, toolbarHeight, gap);

    expect(pos.inside).toBe(false);
    expect(pos.y).toBe(rect.top + rect.height + gap); // 200 + 400 + 16 = 616
    expect(pos.x).toBe(rect.left + rect.width - (toolbarWidth + gap) + gap); // 400 + 600 - 336 + 16 = 680
  });

  it("flips toolbar above selection when colliding with the bottom viewport edge", () => {
    const rect: Rect = { left: 400, top: 700, width: 600, height: 350 };
    // belowY = 700 + 350 + 16 = 1066. With toolbarHeight (40) + gap (16) = 1122 > 1080 -> flips above
    const pos = computeToolbarPosition(rect, viewport, toolbarWidth, toolbarHeight, gap);

    expect(pos.inside).toBe(false);
    expect(pos.y).toBe(rect.top - toolbarHeight - gap); // 700 - 40 - 16 = 644
  });

  it("renders inside selection when both top and bottom edges lack space", () => {
    // Fullscreen-like selection
    const rect: Rect = { left: 0, top: 10, width: 1920, height: 1060 };
    const pos = computeToolbarPosition(rect, viewport, toolbarWidth, toolbarHeight, gap);

    expect(pos.inside).toBe(true);
    expect(pos.y).toBeLessThanOrEqual(viewport.height - toolbarHeight - gap);
    expect(pos.x).toBeLessThanOrEqual(viewport.width - (toolbarWidth + gap));
  });

  it("keeps the expanded toolbar on screen for a narrow tall selection at the right edge", () => {
    const rect = { left: viewport.width - 25, top: 0, width: 25, height: viewport.height };
    const pos = computeToolbarPosition(rect, viewport, 390, 85, gap);
    expect(pos.inside).toBe(true);
    expect(pos.x + 390).toBeLessThanOrEqual(viewport.width - gap);
    expect(pos.y + 85).toBeLessThanOrEqual(viewport.height - gap);
  });

  it("clamps toolbar X coordinate within horizontal viewport boundaries", () => {
    const rect: Rect = { left: 1800, top: 200, width: 200, height: 200 };
    const pos = computeToolbarPosition(rect, viewport, toolbarWidth, toolbarHeight, gap);

    // Toolbar must not overflow 1920 viewport width
    const tw = toolbarWidth + gap;
    expect(pos.x).toBeLessThanOrEqual(viewport.width - tw);
    expect(pos.x).toBeGreaterThanOrEqual(gap);
  });
});

describe("Selection Pan / Shift (shiftRect)", () => {
  const viewport: Viewport = { width: 1920, height: 1080 };

  it("shifts rectangle by delta x and delta y without changing size", () => {
    const rect: Rect = { left: 100, top: 100, width: 200, height: 150 };
    const shifted = shiftRect(rect, 50, -30);

    expect(shifted).toEqual({
      left: 150,
      top: 70,
      width: 200,
      height: 150,
    });
  });

  it("clamps shifted rectangle within viewport boundaries", () => {
    const rect: Rect = { left: 100, top: 100, width: 200, height: 150 };
    const shifted = shiftRect(rect, -200, 1000, viewport);

    expect(shifted.left).toBe(0);
    expect(shifted.top).toBe(1080 - 150); // 930
    expect(shifted.width).toBe(200);
    expect(shifted.height).toBe(150);
  });
});

describe("oppositeCorner", () => {
  const rect: Rect = { left: 10, top: 20, width: 100, height: 50 };

  it("returns the diagonally opposite corner for each handle", () => {
    expect(oppositeCorner(rect, "nw")).toEqual({ x: 110, y: 70 });
    expect(oppositeCorner(rect, "ne")).toEqual({ x: 10, y: 70 });
    expect(oppositeCorner(rect, "sw")).toEqual({ x: 110, y: 20 });
    expect(oppositeCorner(rect, "se")).toEqual({ x: 10, y: 20 });
  });
});

describe("Multi-monitor virtual geometry", () => {
  const macRetina: OverlayDisplay = {
    id: "mac",
    index: 0,
    virtualRect: { left: 0, top: 0, width: 1512, height: 982 },
    scale: 2,
    cssPerVirtual: 1,
    pixelsPerVirtual: 2,
    isPrimary: true,
  };
  const extLoDpi: OverlayDisplay = {
    id: "ext",
    index: 1,
    virtualRect: { left: 1512, top: -98, width: 1920, height: 1080 },
    scale: 1,
    cssPerVirtual: 1,
    pixelsPerVirtual: 1,
    isPrimary: false,
  };
  const winHiDpi: OverlayDisplay = {
    id: "win1",
    index: 0,
    virtualRect: { left: -1920, top: 0, width: 1920, height: 1080 },
    scale: 1.5,
    cssPerVirtual: 1 / 1.5,
    pixelsPerVirtual: 1,
    isPrimary: false,
  };

  it("converts local CSS points to virtual desktop coordinates on macOS and Windows mixed-DPI", () => {
    expect(localToVirtual({ x: 200, y: 150 }, extLoDpi)).toEqual({ x: 1712, y: 52 });
    const winVirtual = localToVirtual({ x: 300, y: 200 }, winHiDpi);
    expect(winVirtual.x).toBeCloseTo(-1920 + 450, 5);
    expect(winVirtual.y).toBeCloseTo(300, 5);

    const localWinRect = virtualToLocalRect({ left: -1920, top: 0, width: 1920, height: 1080 }, winHiDpi);
    expect(localWinRect.left).toBeCloseTo(0, 5);
    expect(localWinRect.width).toBeCloseTo(1280, 5);
    expect(localWinRect.height).toBeCloseTo(720, 5);
  });

  it("computes output pixel size at max pixelsPerVirtual of intersected displays", () => {
    const onExtOnly: Rect = { left: 1600, top: 0, width: 400, height: 300 };
    expect(computeOutputPixelSize(onExtOnly, [macRetina, extLoDpi])).toEqual({
      width: 400,
      height: 300,
    });

    const spanning: Rect = { left: 1400, top: 100, width: 300, height: 200 };
    expect(computeOutputPixelSize(spanning, [macRetina, extLoDpi])).toEqual({
      width: 600,
      height: 400,
    });
  });

  it("resolves anchor display from drag-end point and falls back to largest overlap", () => {
    const spanning: Rect = { left: 1400, top: 100, width: 400, height: 200 };
    expect(resolveAnchorDisplayIndex({ x: 1800, y: 300 }, spanning, [macRetina, extLoDpi], 0)).toBe(1);
    // Endpoint inside dead zone above primary monitor -> falls back to extLoDpi (larger overlap: 288 vs 112)
    expect(resolveAnchorDisplayIndex({ x: 1450, y: -50 }, spanning, [macRetina, extLoDpi], 0)).toBe(1);
    // Badge goes to display containing top-left corner (macRetina), or anchor if top-left is in dead zone
    expect(resolveBadgeDisplayIndex(spanning, [macRetina, extLoDpi], 1)).toBe(0);
    expect(resolveBadgeDisplayIndex({ left: 1400, top: -50, width: 300, height: 200 }, [macRetina, extLoDpi], 1)).toBe(1);
  });

  it("keeps spanning toolbar cleanly inside anchor display", () => {
    const spanning: Rect = { left: 1300, top: 200, width: 500, height: 300 };
    const pos = computeAnchorToolbarPosition(spanning, extLoDpi, 320);
    expect(pos.x).toBeGreaterThanOrEqual(16);
    expect(pos.x + 320 + 16).toBeLessThanOrEqual(extLoDpi.virtualRect.width);
    expect(pos.y).toBeGreaterThanOrEqual(0);
  });

  it("computes desktop bounds and clamps virtual shifts across monitors", () => {
    const displays = [macRetina, extLoDpi];
    expect(desktopBounds(displays)).toEqual({
      left: 0,
      top: -98,
      width: 3432,
      height: 1080,
    });
    const rect: Rect = { left: 1450, top: 100, width: 200, height: 150 };
    expect(clampVirtualShift(rect, 100, -50, displays)).toEqual({
      left: 1550,
      top: 50,
      width: 200,
      height: 150,
    });
  });
});
