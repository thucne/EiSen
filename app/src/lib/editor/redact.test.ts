import { describe, expect, it, vi } from "vitest";
import {
  mosaicTileColor,
  normalizeOpaqueColor,
  paintRedactionPattern,
  redactPalette,
} from "./redact";

describe("redact helpers", () => {
  it("normalizes valid RGB hex colors and rejects alpha/invalid colors back to #000000", () => {
    expect(normalizeOpaqueColor("#ABC")).toBe("#aabbcc");
    expect(normalizeOpaqueColor("  #0F172A  ")).toBe("#0f172a");
    expect(normalizeOpaqueColor("#00000080")).toBe("#000000");
    expect(normalizeOpaqueColor("rgba(0,0,0,0.5)")).toBe("#000000");
    expect(normalizeOpaqueColor("transparent")).toBe("#000000");
    expect(normalizeOpaqueColor("")).toBe("#000000");
  });

  it("derives distinct opaque companion tones for dark, mid, and light base colors", () => {
    for (const hex of ["#000000", "#ef4444", "#ffffff"]) {
      const pal = redactPalette(hex);
      expect(pal.base).toMatch(/^#[0-9a-f]{6}$/);
      expect(pal.stripe).toMatch(/^#[0-9a-f]{6}$/);
      expect(pal.stripe).not.toBe(pal.base);
      expect(pal.mosaicShades).toHaveLength(5);
      for (const shade of pal.mosaicShades) {
        expect(shade).toMatch(/^#[0-9a-f]{6}$/);
      }
      expect(new Set(pal.mosaicShades).size).toBeGreaterThan(1);
    }
  });

  it("selects mosaic cell colors deterministically from seed and coordinates", () => {
    const shades = ["#111111", "#222222", "#333333", "#444444", "#555555"];
    const first = mosaicTileColor(42, 3, 7, shades);
    const second = mosaicTileColor(42, 3, 7, shades);
    expect(first).toBe(second);
    expect(shades).toContain(first);
  });

  it("paints opaque base first and clips pattern strokes strictly within bounds", () => {
    const ops: { kind: string; fill?: string; rect?: number[]; strokes?: number }[] = [];
    let strokeCount = 0;
    const ctx = {
      globalAlpha: 0.2,
      globalCompositeOperation: "multiply",
      filter: "blur(5px)",
      fillStyle: "",
      strokeStyle: "",
      lineWidth: 0,
      lineCap: "round",
      save: vi.fn(),
      restore: vi.fn(),
      beginPath: vi.fn(),
      rect: vi.fn(),
      clip: vi.fn(),
      moveTo: vi.fn(),
      lineTo: vi.fn(),
      stroke: () => {
        strokeCount++;
        ops.push({ kind: "stroke", strokes: strokeCount });
      },
      fillRect: (x: number, y: number, w: number, h: number) => {
        ops.push({ kind: "fillRect", fill: String(ctx.fillStyle), rect: [x, y, w, h] });
      },
    } as unknown as CanvasRenderingContext2D;

    paintRedactionPattern(ctx, { left: 10, top: 20, width: 40, height: 24 }, "#0f172a", "crosshatch", 9, 1);
    expect(ops[0]).toEqual({ kind: "fillRect", fill: "#0f172a", rect: [10, 20, 40, 24] });
    expect(ctx.rect).toHaveBeenCalledWith(10, 20, 40, 24);
    expect(ctx.clip).toHaveBeenCalled();
    expect(strokeCount).toBe(1);

    ops.length = 0;
    paintRedactionPattern(ctx, { left: 0, top: 0, width: 20, height: 16 }, "#ffffff", "mosaic", 5, 1);
    expect(ops[0]).toEqual({ kind: "fillRect", fill: "#ffffff", rect: [0, 0, 20, 16] });
    // 20x16 with 8px tiles => 3 cols x 2 rows = 6 tile fills after the solid base
    expect(ops).toHaveLength(1 + 6);
  });
});
