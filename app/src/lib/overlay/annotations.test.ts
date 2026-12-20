import { describe, expect, it, vi } from "vitest";
import { drawQuickMarks } from "./annotations";

describe("quick annotations", () => {
  it("maps virtual coordinates into the image and uses opaque fill for redaction", () => {
    const ctx = {
      save: vi.fn(), restore: vi.fn(), scale: vi.fn(), translate: vi.fn(),
      fillRect: vi.fn(), fillStyle: "",
    };
    drawQuickMarks(ctx as unknown as CanvasRenderingContext2D, [
      { tool: "redact", start: { x: 35, y: 50 }, end: { x: 15, y: 30 } },
    ], { left: 10, top: 20, width: 100, height: 50 }, 200, 100);
    expect(ctx.scale).toHaveBeenCalledWith(2, 2);
    expect(ctx.translate).toHaveBeenCalledWith(-10, -20);
    expect(ctx.fillStyle).toBe("#111111");
    expect(ctx.fillRect).toHaveBeenCalledWith(15, 30, 20, 20);
  });
});
