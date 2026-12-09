export type RedactPattern = "solid" | "stripes" | "crosshatch" | "mosaic";

export const REDACT_PATTERNS: readonly RedactPattern[] = [
  "solid",
  "stripes",
  "crosshatch",
  "mosaic",
];

/** Default opaque black fill used when no custom opaque hex is supplied. */
export const DEFAULT_REDACT_FILL = "#000000";

/** Normalize any color input to a 6-digit opaque hex RGB string (`#rrggbb`).
 *  Alpha-bearing or invalid colors fall back to `#000000` so a redaction can
 *  never become see-through. */
export function normalizeOpaqueColor(input: string | undefined | null): string {
  if (typeof input !== "string") return DEFAULT_REDACT_FILL;
  const trimmed = input.trim();
  const six = /^#([0-9a-f]{6})$/i.exec(trimmed);
  if (six) return `#${six[1].toLowerCase()}`;
  const three = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(trimmed);
  if (three) {
    const [, r, g, b] = three;
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase();
  }
  return DEFAULT_REDACT_FILL;
}

function parseRgb(hex: string): [number, number, number] {
  const normalized = normalizeOpaqueColor(hex);
  const r = parseInt(normalized.slice(1, 3), 16);
  const g = parseInt(normalized.slice(3, 5), 16);
  const b = parseInt(normalized.slice(5, 7), 16);
  return [r, g, b];
}

function formatHex(r: number, g: number, b: number): string {
  const ch = (n: number) =>
    Math.max(0, Math.min(255, Math.round(n)))
      .toString(16)
      .padStart(2, "0");
  return `#${ch(r)}${ch(g)}${ch(b)}`;
}

function mixRgb(
  a: [number, number, number],
  b: [number, number, number],
  t: number,
): string {
  const clamped = Math.max(0, Math.min(1, t));
  return formatHex(
    a[0] + (b[0] - a[0]) * clamped,
    a[1] + (b[1] - a[1]) * clamped,
    a[2] + (b[2] - a[2]) * clamped,
  );
}

export interface RedactPalette {
  base: string;
  stripe: string;
  mosaicShades: readonly string[];
}

/** Derive 100%-opaque companion shades from a base redaction color. */
export function redactPalette(baseColor: string): RedactPalette {
  const base = normalizeOpaqueColor(baseColor);
  const rgb = parseRgb(base);
  const lum = (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]) / 255;
  const white: [number, number, number] = [255, 255, 255];
  const black: [number, number, number] = [0, 0, 0];

  const stripe = lum < 0.42 ? mixRgb(rgb, white, 0.24) : mixRgb(rgb, black, 0.2);

  let mosaicShades: string[];
  if (lum < 0.14) {
    mosaicShades = [
      base,
      mixRgb(rgb, white, 0.08),
      mixRgb(rgb, white, 0.16),
      mixRgb(rgb, white, 0.24),
      mixRgb(rgb, white, 0.34),
    ];
  } else if (lum > 0.86) {
    mosaicShades = [
      base,
      mixRgb(rgb, black, 0.07),
      mixRgb(rgb, black, 0.14),
      mixRgb(rgb, black, 0.22),
      mixRgb(rgb, black, 0.3),
    ];
  } else {
    mosaicShades = [
      mixRgb(rgb, black, 0.24),
      mixRgb(rgb, black, 0.12),
      base,
      mixRgb(rgb, white, 0.14),
      mixRgb(rgb, white, 0.28),
    ];
  }
  return { base, stripe, mosaicShades };
}

/** Deterministic PRNG color pick per mosaic cell — reads zero source pixels. */
export function mosaicTileColor(
  seedId: number,
  col: number,
  row: number,
  shades: readonly string[],
): string {
  if (shades.length === 0) return DEFAULT_REDACT_FILL;
  let h = (Math.imul(seedId | 0, 374761393) + Math.imul(col | 0, 668265263) + Math.imul(row | 0, 2147483647)) >>> 0;
  h = Math.imul(h ^ (h >>> 13), 1274126177) >>> 0;
  h ^= h >>> 16;
  return shades[h % shades.length];
}

export interface RedactRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Paint a 100%-opaque redaction directly onto a 2D canvas context. Always
 *  fills the full solid base first so zero underlying pixels can leak, then
 *  clips any pattern overlay strictly to the rect. */
export function paintRedactionPattern(
  ctx: CanvasRenderingContext2D,
  rect: RedactRect,
  color: string,
  pattern: RedactPattern,
  seedId: number,
  scale: number,
): void {
  const { left, top, width, height } = rect;
  if (width <= 0 || height <= 0) return;
  const palette = redactPalette(color);

  ctx.save();
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = "source-over";
  ctx.filter = "none";
  ctx.fillStyle = palette.base;
  ctx.fillRect(left, top, width, height);

  if (pattern === "solid") {
    ctx.restore();
    return;
  }

  ctx.beginPath();
  ctx.rect(left, top, width, height);
  ctx.clip();

  const effectiveScale = Number.isFinite(scale) && scale > 0 ? scale : 1;

  if (pattern === "mosaic") {
    const tile = Math.max(4, Math.round(8 * effectiveScale));
    const cols = Math.ceil(width / tile);
    const rows = Math.ceil(height / tile);
    for (let row = 0; row < rows; row++) {
      const y = top + row * tile;
      const h = Math.min(tile, top + height - y);
      for (let col = 0; col < cols; col++) {
        const x = left + col * tile;
        const w = Math.min(tile, left + width - x);
        ctx.fillStyle = mosaicTileColor(seedId, col, row, palette.mosaicShades);
        ctx.fillRect(x, y, w, h);
      }
    }
    ctx.restore();
    return;
  }

  const step = Math.max(6, Math.round(12 * effectiveScale));
  const lineWidth = Math.max(2, Math.round(4 * effectiveScale));
  ctx.strokeStyle = palette.stripe;
  ctx.lineWidth = lineWidth;
  ctx.lineCap = "butt";

  ctx.beginPath();
  for (let offset = -height; offset < width + height; offset += step) {
    ctx.moveTo(left + offset, top + height);
    ctx.lineTo(left + offset + height, top);
  }
  if (pattern === "crosshatch") {
    for (let offset = -height; offset < width + height; offset += step) {
      ctx.moveTo(left + offset, top);
      ctx.lineTo(left + offset + height, top + height);
    }
  }
  ctx.stroke();
  ctx.restore();
}
