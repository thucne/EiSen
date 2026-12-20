import { describe, expect, it, vi } from "vitest";
import {
  addNamedPreset, appearanceBackground, appearanceLayout, clampZoom,
  composeAppearance, defaultAppearance,
} from "./appearance";

describe("appearance layout", () => {
  it("preserves the original dimensions when disabled", () => {
    expect(appearanceLayout(800, 600, defaultAppearance)).toMatchObject({
      width: 800, height: 600, x: 0, y: 0, radius: 0, shadow: 0,
    });
  });
  it("centers the image with padding and expands to the selected aspect", () => {
    const l = appearanceLayout(800, 600, { ...defaultAppearance, enabled: true, padding: 40, aspect: "16:9" });
    expect(l.width).toBeGreaterThanOrEqual(880);
    expect(l.height).toBeGreaterThanOrEqual(680);
    expect(l.width / l.height).toBeCloseTo(16 / 9, 2);
    expect(l.x * 2 + l.imageWidth).toBe(l.width);
    expect(l.y * 2 + l.imageHeight).toBe(l.height);
  });
  it("clamps padding and corner radius", () => {
    const l = appearanceLayout(10, 20, { ...defaultAppearance, enabled: true, padding: 999, radius: 64 });
    expect(l).toMatchObject({ width: 330, height: 340, radius: 5 });
  });
  it("uses the same background choices for preview", () => {
    expect(appearanceBackground({ ...defaultAppearance, background: "solid", color: "#123456" })).toBe("#123456");
    expect(appearanceBackground(defaultAppearance)).toContain("linear-gradient(135deg");
    expect(appearanceBackground({ ...defaultAppearance, background: "image", image: "data:image/png;base64,abc" })).toContain("data:image/png");
  });
});

describe("appearance presets and zoom", () => {
  it("replaces named presets and snapshots their settings", () => {
    const initial = addNamedPreset([], " My preset ", defaultAppearance);
    const next = addNamedPreset(initial, "My preset", { ...defaultAppearance, padding: 20 });
    expect(next).toHaveLength(1);
    expect(next[0].values.padding).toBe(20);
    expect(initial[0].values.padding).toBe(48);
    expect(addNamedPreset(next, " ", defaultAppearance)).toBe(next);
  });
  it("bounds zoom and handles invalid values", () => {
    expect(clampZoom(0)).toBe(0.1);
    expect(clampZoom(100)).toBe(5);
    expect(clampZoom(NaN)).toBe(1);
  });
  it("returns original bytes when disabled", async () => {
    const bytes = new Uint8Array([1, 2, 3]);
    expect(await composeAppearance(bytes, 20, 10, 2, defaultAppearance)).toBe(bytes);
  });
  it("composes a rounded image over a scaled solid background", async () => {
    const ctx = {
      fillStyle: "", shadowColor: "", shadowBlur: 0, shadowOffsetY: 0,
      fillRect: vi.fn(), save: vi.fn(), restore: vi.fn(), beginPath: vi.fn(),
      rect: vi.fn(), roundRect: vi.fn(), fill: vi.fn(), clip: vi.fn(), drawImage: vi.fn(),
    };
    const canvas = {
      width: 0, height: 0, getContext: () => ctx,
      toBlob: (cb: (b: Blob) => void) => cb({ arrayBuffer: async () => new ArrayBuffer(2) } as Blob),
    };
    class ImmediateImage {
      onload: (() => void) | null = null;
      set src(_src: string) { this.onload?.(); }
    }
    const revoke = vi.fn();
    vi.stubGlobal("document", { createElement: () => canvas });
    vi.stubGlobal("Image", ImmediateImage);
    vi.stubGlobal("URL", { createObjectURL: () => "blob:test", revokeObjectURL: revoke });
    try {
      await composeAppearance(new Uint8Array([1]), 100, 50, 2, {
        ...defaultAppearance, enabled: true, background: "solid", padding: 10, radius: 5,
      });
      expect(canvas).toMatchObject({ width: 240, height: 140 });
      expect(ctx.fillRect).toHaveBeenCalledWith(0, 0, 240, 140);
      expect(ctx.roundRect).toHaveBeenCalledWith(20, 20, 200, 100, 10);
      expect(ctx.clip).toHaveBeenCalledWith("evenodd");
      expect(ctx.drawImage).toHaveBeenCalledWith(expect.any(ImmediateImage), 20, 20, 200, 100);
      expect(revoke).toHaveBeenCalledWith("blob:test");
    } finally { vi.unstubAllGlobals(); }
  });
});
