import type { Rect } from "./elements";
import { exportCropRect, exportPixelSize } from "./exportPipeline";

export interface Block extends Rect { text: string; qr: boolean }
export type Format = "text" | "code" | "table";
export type MatchKind = "email" | "url" | "color";

export interface TextMatch {
  kind: MatchKind;
  value: string;
  start: number;
  end: number;
}

export interface RecognitionSnapshot {
  bytes: Uint8Array;
  frame: Rect;
}

export type TranslationSelectionResult =
  | { ok: true; text: string }
  | { ok: false; reason: "empty" | "qr" | "url" };

export const MAX_PASTE_IMAGE_BYTES = 96 * 1024 * 1024;
const ACCEPTED_PASTE_MIMES = new Set(["image/png", "image/jpeg"]);

const SENSITIVE_RE =
  /[^\s@]+@[^\s@]+\.[^\s@]+|(?:\d[. -]?){8,}|\b(?:\d{1,3}\.){3}\d{1,3}\b|\b(?:sk[-_]|gh[pousr]_|github_pat_|AKIA|eyJ)[\w.-]{8,}|(?:bearer\s+|(?:api.?key|token|password|secret|mật khẩu)\s*[:=]\s*)\S+/iu;

const URL_RE =
  /(?<![A-Za-z0-9+.-])(?:https?:\/\/[^\s<>"'`]+|www\.[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+(?:\/[^\s<>"'`]*)?)/gi;

const ANY_URI_RE =
  /(?<![A-Za-z0-9+.-])(?:https?:\/\/|ftp:\/\/|file:\/\/|mailto:|tel:|data:|javascript:|www\.[A-Za-z0-9-]+\.)/i;

const EMAIL_RE =
  /(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}(?![A-Za-z0-9-])/g;

const HEX_COLOR_RE =
  /(?<![\w#])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{4}|[0-9a-fA-F]{3})(?![\w])/g;

const FUNC_COLOR_RE =
  /(?<![\w-])(?:rgba?\(\s*\d{1,3}(?:\.\d+)?%?(?:\s*,\s*\d{1,3}(?:\.\d+)?%?){2}(?:\s*,\s*(?:0|1|0?\.\d+|\d{1,3}%))?\s*\)|rgba?\(\s*\d{1,3}(?:\.\d+)?%?(?:\s+\d{1,3}(?:\.\d+)?%?){2}(?:\s*\/\s*(?:0|1|0?\.\d+|\d{1,3}%))?\s*\)|hsla?\(\s*\d{1,3}(?:\.\d+)?(?:deg|rad|grad|turn)?(?:\s*,\s*\d{1,3}(?:\.\d+)?%){2}(?:\s*,\s*(?:0|1|0?\.\d+|\d{1,3}%))?\s*\)|hsla?\(\s*\d{1,3}(?:\.\d+)?(?:deg|rad|grad|turn)?(?:\s+\d{1,3}(?:\.\d+)?%){2}(?:\s*\/\s*(?:0|1|0?\.\d+|\d{1,3}%))?\s*\))/gi;

const SAFE_HEX_COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/;
const SAFE_FUNC_COLOR_RE =
  /^(?:rgba?|hsla?)\(\s*[0-9.]+%?(?:deg|rad|grad|turn)?(?:\s*[, ]\s*[0-9.]+%?){2}(?:\s*[,/]\s*[0-9.]+%?)?\s*\)$/i;

function clamp01(value: number): number {
  return Math.max(0, Math.min(1, value));
}

function isFinitePositiveRect(r: Rect): boolean {
  return (
    Number.isFinite(r.x) &&
    Number.isFinite(r.y) &&
    Number.isFinite(r.width) &&
    Number.isFinite(r.height) &&
    r.width > 0 &&
    r.height > 0
  );
}

export function sensitive({ text, qr }: Block): boolean {
  return qr || SENSITIVE_RE.test(text);
}

/** Clamps a normalized OCR/QR box into [0, 1] space; returns null for invalid/empty geometry. */
export function clampNormalizedRect(rect: Rect): Rect | null {
  if (!isFinitePositiveRect(rect)) return null;
  const x0 = clamp01(rect.x);
  const y0 = clamp01(rect.y);
  const x1 = clamp01(rect.x + rect.width);
  const y1 = clamp01(rect.y + rect.height);
  if (x1 <= x0 || y1 <= y0) return null;
  return { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
}

/** Logical coordinate frame matching the exact pixel rectangle exported by `renderAnnotatedPng`. */
export function cropFrameForExport(
  crop: Rect | null | undefined,
  canvasW: number,
  canvasH: number,
  exportScale: number | undefined | null,
): Rect {
  const { width: pxW, height: pxH, scale } = exportPixelSize(canvasW, canvasH, exportScale);
  const kept = exportCropRect(crop, { width: pxW, height: pxH }, scale);
  return {
    x: kept.left / scale,
    y: kept.top / scale,
    width: kept.width / scale,
    height: kept.height / scale,
  };
}

export function toRect(block: Block, crop: Rect): Rect {
  const normalized = clampNormalizedRect(block);
  if (!normalized || !isFinitePositiveRect(crop)) {
    return { x: Number.isFinite(crop.x) ? crop.x : 0, y: Number.isFinite(crop.y) ? crop.y : 0, width: 0, height: 0 };
  }
  const x = Math.max(0, Math.floor(normalized.x * crop.width) - 3);
  const y = Math.max(0, Math.floor(normalized.y * crop.height) - 3);
  const right = Math.min(crop.width, Math.ceil((normalized.x + normalized.width) * crop.width) + 3);
  const bottom = Math.min(crop.height, Math.ceil((normalized.y + normalized.height) * crop.height) + 3);
  return {
    x: x + crop.x,
    y: y + crop.y,
    width: Math.max(0, right - x),
    height: Math.max(0, bottom - y),
  };
}

export function formatted(blocks: Block[], mode: Format): string {
  if (!blocks.length) return "";
  if (mode === "text") return blocks.map((b) => b.text).join("\n");
  const rows: Block[][] = [];
  const start = Math.min(...blocks.map((b) => b.x));
  const widths = blocks.map((b) => b.width / Math.max(1, b.text.length)).sort((a, b) => a - b);
  const step = Math.max(0.001, widths[Math.floor(widths.length / 2)] ?? 0.01);
  for (const b of blocks.slice().sort((a, b) => a.y - b.y)) {
    const row = rows.at(-1);
    if (row && Math.abs(row[0].y - b.y) <= Math.min(row[0].height, b.height) / 2) row.push(b);
    else rows.push([b]);
  }
  return rows.map((row) => {
    row.sort((a, b) => a.x - b.x);
    if (mode === "table") {
      return row
        .flatMap((b) => b.text.split(/\s{2,}|\t/))
        .map((cell) => (/^[=+@-]/.test(cell.trimStart()) ? "'" + cell : cell))
        .join("\t");
    }
    return " ".repeat(Math.min(120, Math.max(0, Math.round((row[0].x - start) / step)))) + row.map((b) => b.text).join(" ");
  }).join("\n");
}

function countChar(str: string, ch: string): number {
  let n = 0;
  for (let i = 0; i < str.length; i++) if (str[i] === ch) n++;
  return n;
}

function trimTrailingUrlPunctuation(raw: string): string {
  let out = raw;
  while (out.length > 0) {
    const last = out[out.length - 1];
    if (".,;:!?'\"`".includes(last)) {
      out = out.slice(0, -1);
      continue;
    }
    if (last === ")" && countChar(out, ")") > countChar(out, "(")) {
      out = out.slice(0, -1);
      continue;
    }
    if (last === "]" && countChar(out, "]") > countChar(out, "[")) {
      out = out.slice(0, -1);
      continue;
    }
    break;
  }
  return out;
}

export function isSafeCssColor(value: string): boolean {
  const trimmed = value.trim();
  return SAFE_HEX_COLOR_RE.test(trimmed) || SAFE_FUNC_COLOR_RE.test(trimmed);
}

/** Extracts non-overlapping URL, email, and CSS color matches inside a single OCR line.
 *  Precedence: URL > email > color so URL fragments (`#fff`) and userinfo (`u@host`) stay intact. */
export function extractMatches(text: string): TextMatch[] {
  if (!text) return [];
  const candidates: Array<TextMatch & { priority: number }> = [];

  for (const m of text.matchAll(URL_RE)) {
    const raw = m[0];
    const value = trimTrailingUrlPunctuation(raw);
    const start = m.index ?? 0;
    if (value.length > 0) {
      candidates.push({ kind: "url", value, start, end: start + value.length, priority: 3 });
    }
  }
  for (const m of text.matchAll(EMAIL_RE)) {
    const value = m[0];
    const start = m.index ?? 0;
    candidates.push({ kind: "email", value, start, end: start + value.length, priority: 2 });
  }
  for (const re of [FUNC_COLOR_RE, HEX_COLOR_RE]) {
    for (const m of text.matchAll(re)) {
      const value = m[0];
      const start = m.index ?? 0;
      if (isSafeCssColor(value)) {
        candidates.push({ kind: "color", value, start, end: start + value.length, priority: 1 });
      }
    }
  }

  candidates.sort((a, b) => b.priority - a.priority || a.start - b.start || b.end - a.end);
  const accepted: TextMatch[] = [];
  for (const c of candidates) {
    const overlaps = accepted.some((a) => c.start < a.end && c.end > a.start);
    if (!overlaps) accepted.push({ kind: c.kind, value: c.value, start: c.start, end: c.end });
  }
  return accepted.sort((a, b) => a.start - b.start);
}

/** Returns unique match chips by kind + exact literal value, preserving first-seen order. */
export function uniqueMatches(text: string): TextMatch[] {
  const seen = new Set<string>();
  const out: TextMatch[] = [];
  for (const m of extractMatches(text)) {
    const key = `${m.kind}:${m.value}`;
    if (!seen.has(key)) {
      seen.add(key);
      out.push(m);
    }
  }
  return out;
}

export function containsUrl(text: string): boolean {
  return ANY_URI_RE.test(text);
}

/** Validates an explicit user text selection before any local translation handoff.
 *  Never permits empty text, QR payloads, or URLs/URIs to be handed off. */
export function evaluateTranslationSelection(
  selectedText: string,
  blocks: readonly Block[],
  fromQrElement = false,
): TranslationSelectionResult {
  const text = selectedText.trim();
  if (!text) return { ok: false, reason: "empty" };
  if (fromQrElement) return { ok: false, reason: "qr" };
  for (const b of blocks) {
    if (!b.qr) continue;
    const payload = b.text.trim();
    if (!payload) continue;
    if (text === payload || (payload.length >= 4 && text.includes(payload))) {
      return { ok: false, reason: "qr" };
    }
  }
  if (containsUrl(text)) return { ok: false, reason: "url" };
  return { ok: true, text };
}

export function isAcceptedPasteImageMime(mime: string): boolean {
  return ACCEPTED_PASTE_MIMES.has(mime.trim().toLowerCase());
}

/** Extracts the first PNG/JPEG File strictly from `ClipboardEvent.clipboardData.items`
 *  (never falls back to `clipboardData.files` or async clipboard reads). */
export function extractPasteImageFile(event: ClipboardEvent): File | null {
  const items = event.clipboardData?.items;
  if (!items) return null;
  for (let i = 0; i < items.length; i++) {
    const item = items[i];
    if (item && item.kind === "file" && isAcceptedPasteImageMime(item.type)) {
      return item.getAsFile();
    }
  }
  return null;
}

/** Returns true when a paste target is an editable field whose default text paste must be preserved. */
export function isEditablePasteTarget(target: EventTarget | null): boolean {
  if (typeof Element === "undefined" || !(target instanceof Element)) return false;
  if (target.closest("input, textarea, select")) return true;
  const editable = target.closest("[contenteditable]");
  if (!editable) return false;
  const value = editable.getAttribute("contenteditable");
  return value === "" || value?.toLowerCase() === "true" || value?.toLowerCase() === "plaintext-only";
}
