import { describe, expect, it, vi } from "vitest";
import {
  clampNormalizedRect,
  containsUrl,
  cropFrameForExport,
  evaluateTranslationSelection,
  extractMatches,
  extractPasteImageFile,
  formatted,
  isAcceptedPasteImageMime,
  isSafeCssColor,
  sensitive,
  toRect,
  uniqueMatches,
} from "./recognition";

const b = { x: 0.1, y: 0.1, width: 0.1, height: 0.1, text: "abcde", qr: false };

describe("interactive OCR", () => {
  it("maps back into cropped logical coordinates with an opaque margin", () => {
    expect(toRect(b, { x: 50, y: 20, width: 100, height: 200 })).toEqual({
      x: 57,
      y: 37,
      width: 16,
      height: 26,
    });
  });

  it("clamps out-of-bounds and rejects invalid or empty blocks in toRect", () => {
    expect(toRect({ ...b, x: -0.2, width: 0.3 }, { x: 10, y: 20, width: 100, height: 100 })).toEqual({
      x: 10,
      y: 27,
      width: 13,
      height: 16,
    });
    expect(toRect({ ...b, width: 0 }, { x: 10, y: 20, width: 100, height: 100 })).toEqual({
      x: 10,
      y: 20,
      width: 0,
      height: 0,
    });
    expect(toRect({ ...b, x: Number.NaN }, { x: 10, y: 20, width: 100, height: 100 })).toEqual({
      x: 10,
      y: 20,
      width: 0,
      height: 0,
    });
    expect(clampNormalizedRect({ x: 1, y: 0, width: 0.2, height: 0.5 })).toBeNull();
    const clamped = clampNormalizedRect({ x: -0.1, y: 0.2, width: 0.4, height: 0.5 });
    expect(clamped?.x).toBe(0);
    expect(clamped?.y).toBeCloseTo(0.2);
    expect(clamped?.width).toBeCloseTo(0.3);
    expect(clamped?.height).toBeCloseTo(0.5);
  });

  it("computes the exact logical crop frame matching Retina export rounding", () => {
    expect(cropFrameForExport(null, 400, 200, 2)).toEqual({ x: 0, y: 0, width: 400, height: 200 });
    expect(cropFrameForExport({ x: 50, y: 20, width: 100, height: 80 }, 400, 200, 2)).toEqual({
      x: 50,
      y: 20,
      width: 100,
      height: 80,
    });
    expect(cropFrameForExport({ x: 50.3, y: 20.4, width: 100, height: 80 }, 400, 200, 2)).toEqual({
      x: 50.5,
      y: 20.5,
      width: 100,
      height: 80,
    });
  });

  it("suggests full lines for review", () => {
    for (const text of ["a@b.co", "token: abc", "192.168.0.1", "+84 987 123 456", "sk-abcdefghij"]) {
      expect(sensitive({ ...b, text })).toBe(true);
    }
    expect(sensitive({ ...b, qr: true })).toBe(true);
    expect(sensitive(b)).toBe(false);
  });

  it("preserves indentation, handles empty input, and guards spreadsheet formulas", () => {
    expect(formatted([], "text")).toBe("");
    expect(formatted([], "code")).toBe("");
    expect(formatted([], "table")).toBe("");
    expect(formatted([b, { ...b, y: 0.3, x: 0.18 }], "code")).toBe("abcde\n    abcde");
    expect(formatted([{ ...b, x: 0.5, text: "=1+1" }, b], "table")).toBe("abcde\t'=1+1");
  });

  it("extracts individual email, URL, and color matches with URL precedence", () => {
    const line = "Contact ops@example.com, visit (https://user@example.com/a_(b)#ff00aa), colors #0f172a #abc rgb(255, 0, 128) hsl(210, 50%, 40%) issue#123.";
    expect(extractMatches(line).map((m) => [m.kind, m.value])).toEqual([
      ["email", "ops@example.com"],
      ["url", "https://user@example.com/a_(b)#ff00aa"],
      ["color", "#0f172a"],
      ["color", "#abc"],
      ["color", "rgb(255, 0, 128)"],
      ["color", "hsl(210, 50%, 40%)"],
    ]);
    expect(uniqueMatches("#fff and #fff and #000").map((m) => m.value)).toEqual(["#fff", "#000"]);
    expect(extractMatches("mailto:team@example.org").map((m) => [m.kind, m.value])).toEqual([
      ["email", "team@example.org"],
    ]);
  });

  it("validates safe CSS colors strictly", () => {
    expect(isSafeCssColor("#fff")).toBe(true);
    expect(isSafeCssColor("#11223344")).toBe(true);
    expect(isSafeCssColor("rgb(255, 0, 128)")).toBe(true);
    expect(isSafeCssColor("rgba(15, 23, 42, 0.5)")).toBe(true);
    expect(isSafeCssColor("hsl(210deg 50% 40% / 50%)")).toBe(true);
    expect(isSafeCssColor("url(https://evil.example/x)")).toBe(false);
    expect(isSafeCssColor("#fff; background: red")).toBe(false);
  });

  it("detects URLs and blocks empty, QR, and URL selections from translation handoff", () => {
    expect(containsUrl("https://example.com")).toBe(true);
    expect(containsUrl("www.example.com/path")).toBe(true);
    expect(containsUrl("mailto:a@b.co")).toBe(true);
    expect(containsUrl("Plain translated sentence.")).toBe(false);

    const blocks = [
      { ...b, text: "Hello world", qr: false },
      { ...b, text: "SECRET-QR-TOKEN", qr: true },
    ];
    expect(evaluateTranslationSelection("   ", blocks)).toEqual({ ok: false, reason: "empty" });
    expect(evaluateTranslationSelection("Hello", blocks, true)).toEqual({ ok: false, reason: "qr" });
    expect(evaluateTranslationSelection("Contains SECRET-QR-TOKEN inside", blocks)).toEqual({
      ok: false,
      reason: "qr",
    });
    expect(evaluateTranslationSelection("Visit https://example.com", blocks)).toEqual({
      ok: false,
      reason: "url",
    });
    expect(evaluateTranslationSelection("  Hello world  ", blocks)).toEqual({
      ok: true,
      text: "Hello world",
    });
  });

  it("extracts PNG/JPEG only from ClipboardEvent.clipboardData.items", () => {
    expect(isAcceptedPasteImageMime("image/png")).toBe(true);
    expect(isAcceptedPasteImageMime("IMAGE/JPEG")).toBe(true);
    expect(isAcceptedPasteImageMime("image/webp")).toBe(false);
    expect(isAcceptedPasteImageMime("image/svg+xml")).toBe(false);

    const pngFile = { name: "clip.png", type: "image/png" } as File;
    const filesOnlyEvent = {
      clipboardData: { items: [], files: [pngFile] },
    } as unknown as ClipboardEvent;
    expect(extractPasteImageFile(filesOnlyEvent)).toBeNull();

    const webpAndText = {
      clipboardData: {
        items: [
          { kind: "string", type: "text/plain", getAsFile: vi.fn(() => null) },
          { kind: "file", type: "image/webp", getAsFile: vi.fn(() => pngFile) },
        ],
      },
    } as unknown as ClipboardEvent;
    expect(extractPasteImageFile(webpAndText)).toBeNull();

    const validJpeg = {
      clipboardData: {
        items: [
          { kind: "string", type: "text/plain", getAsFile: vi.fn(() => null) },
          { kind: "file", type: "image/jpeg", getAsFile: () => pngFile },
        ],
      },
    } as unknown as ClipboardEvent;
    expect(extractPasteImageFile(validJpeg)).toBe(pngFile);
  });
});
