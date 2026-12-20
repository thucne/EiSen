export type BackgroundKind = "gradient" | "solid" | "image";
export type Aspect = "original" | "1:1" | "4:3" | "16:9" | "3:2" | "9:16";

export interface Appearance {
  enabled: boolean;
  background: BackgroundKind;
  color: string;
  gradientStart: string;
  gradientEnd: string;
  image: string | null;
  padding: number;
  radius: number;
  shadow: number;
  aspect: Aspect;
  keepOpen: boolean;
}

export const defaultAppearance: Appearance = {
  enabled: false, background: "gradient", color: "#64748b",
  gradientStart: "#6366f1", gradientEnd: "#ec4899", image: null,
  padding: 48, radius: 12, shadow: 32, aspect: "original", keepOpen: false,
};

export const appearancePresets = [
  { name: "Sunset", values: { background: "gradient", gradientStart: "#f97316", gradientEnd: "#db2777", padding: 48, radius: 12, shadow: 32, aspect: "original" } },
  { name: "Ocean", values: { background: "gradient", gradientStart: "#0891b2", gradientEnd: "#4338ca", padding: 48, radius: 12, shadow: 32, aspect: "original" } },
  { name: "Slate", values: { background: "solid", color: "#334155", padding: 40, radius: 8, shadow: 24, aspect: "original" } },
] as const;

export interface AppearanceLayout {
  width: number;
  height: number;
  x: number;
  y: number;
  imageWidth: number;
  imageHeight: number;
  radius: number;
  shadow: number;
}

/** Padding is in logical image pixels. Aspect ratios expand the background only. */
export function appearanceLayout(width: number, height: number, a: Appearance): AppearanceLayout {
  const padding = a.enabled ? Math.max(0, Math.min(160, a.padding)) : 0;
  let outW = width + padding * 2;
  let outH = height + padding * 2;
  if (a.enabled && a.aspect !== "original") {
    const [x, y] = a.aspect.split(":").map(Number);
    const ratio = x / y;
    if (outW / outH < ratio) outW = outH * ratio;
    else outH = outW / ratio;
  }
  outW = Math.ceil(outW);
  outH = Math.ceil(outH);
  return {
    width: outW, height: outH, x: (outW - width) / 2, y: (outH - height) / 2,
    imageWidth: width, imageHeight: height,
    radius: a.enabled ? Math.max(0, Math.min(a.radius, width / 2, height / 2)) : 0,
    shadow: a.enabled ? Math.max(0, Math.min(64, a.shadow)) : 0,
  };
}

export function appearanceBackground(a: Appearance): string {
  if (a.background === "image" && a.image) return `center / cover no-repeat url("${a.image}")`;
  if (a.background === "solid") return a.color;
  return `linear-gradient(135deg, ${a.gradientStart}, ${a.gradientEnd})`;
}

export function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.onload = () => resolve(image);
    image.onerror = () => reject(new Error("Failed to load image"));
    image.src = src;
  });
}

/** Compose the annotated, cropped image using the same layout as the preview. */
export async function composeAppearance(
  bytes: Uint8Array, width: number, height: number, scale: number, a: Appearance,
): Promise<Uint8Array> {
  if (!a.enabled) return bytes;
  const layout = appearanceLayout(width, height, a);
  const url = URL.createObjectURL(new Blob([new Uint8Array(bytes)], { type: "image/png" }));
  try {
    const image = await loadImage(url);
    const canvas = document.createElement("canvas");
    if (layout.width * layout.height * scale * scale > 64_000_000 ||
        Math.max(layout.width, layout.height) * scale > 32768) {
      throw new Error("Image too large. Reduce padding or use the original aspect ratio.");
    }
    canvas.width = Math.round(layout.width * scale);
    canvas.height = Math.round(layout.height * scale);
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("Failed to prepare appearance canvas");
    const w = canvas.width, h = canvas.height;
    if (a.background === "image" && a.image) {
      const bg = await loadImage(a.image);
      const factor = Math.max(w / bg.width, h / bg.height);
      ctx.drawImage(bg, (w - bg.width * factor) / 2, (h - bg.height * factor) / 2, bg.width * factor, bg.height * factor);
    } else if (a.background === "solid") {
      ctx.fillStyle = a.color;
      ctx.fillRect(0, 0, w, h);
    } else {
      // CSS 135deg points down and right. Project the rectangle onto that axis.
      const gradient = ctx.createLinearGradient((w - h) / 4, (h - w) / 4, (3 * w + h) / 4, (3 * h + w) / 4);
      gradient.addColorStop(0, a.gradientStart);
      gradient.addColorStop(1, a.gradientEnd);
      ctx.fillStyle = gradient;
      ctx.fillRect(0, 0, w, h);
    }
    const x = layout.x * scale, y = layout.y * scale;
    const iw = width * scale, ih = height * scale, r = layout.radius * scale;
    if (layout.shadow > 0) {
      // CSS box-shadow is clipped out of the interior, including transparent pixels.
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, w, h);
      ctx.roundRect(x, y, iw, ih, r);
      ctx.clip("evenodd");
      ctx.shadowColor = "rgba(0,0,0,0.4)";
      ctx.shadowBlur = layout.shadow * scale;
      ctx.shadowOffsetY = layout.shadow * scale / 4;
      ctx.fillStyle = "#000";
      ctx.beginPath();
      ctx.roundRect(x, y, iw, ih, r);
      ctx.fill();
      ctx.restore();
    }
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(x, y, iw, ih, r);
    ctx.clip();
    ctx.drawImage(image, x, y, iw, ih);
    ctx.restore();
    const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob(
      (b) => b ? resolve(b) : reject(new Error("Failed to encode appearance")), "image/png",
    ));
    return new Uint8Array(await blob.arrayBuffer());
  } finally {
    URL.revokeObjectURL(url);
  }
}

export interface NamedPreset { name: string; values: Appearance }
export function addNamedPreset(presets: NamedPreset[], name: string, values: Appearance): NamedPreset[] {
  const trimmed = name.trim().slice(0, 60);
  if (!trimmed) return presets;
  return [...presets.filter((p) => p.name !== trimmed), { name: trimmed, values: { ...values } }];
}

export function clampZoom(value: number): number {
  return Math.max(0.1, Math.min(5, Number.isFinite(value) ? value : 1));
}
