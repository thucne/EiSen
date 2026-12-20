import type { Point, Rect } from "./geometry";

export type QuickTool = "arrow" | "rect" | "redact" | "text" | "highlight";
export interface QuickMark {
  tool: QuickTool;
  start: Point;
  end: Point;
  text?: string;
}

export function drawQuickMarks(ctx: CanvasRenderingContext2D, marks: QuickMark[], rect: Rect, width: number, height: number) {
  const sx = width / rect.width;
  const sy = height / rect.height;
  ctx.save();
  ctx.scale(sx, sy);
  ctx.translate(-rect.left, -rect.top);
  for (const m of marks) {
    const { x, y } = m.start;
    const dx = m.end.x - x, dy = m.end.y - y;
    const left = Math.min(x, m.end.x), top = Math.min(y, m.end.y);
    const w = Math.abs(dx), h = Math.abs(dy);
    ctx.save();
    ctx.strokeStyle = "#ff4545";
    ctx.fillStyle = "#ff4545";
    ctx.lineWidth = 3;
    ctx.lineCap = "round";
    if (m.tool === "redact" || m.tool === "highlight") {
      ctx.fillStyle = m.tool === "redact" ? "#111111" : "rgba(255,230,0,0.4)";
      if (m.tool === "redact") {
        // Cover every touched output pixel, including fractional edges.
        const x0 = Math.floor((left - rect.left) * sx) / sx + rect.left;
        const y0 = Math.floor((top - rect.top) * sy) / sy + rect.top;
        const x1 = Math.ceil((left + w - rect.left) * sx) / sx + rect.left;
        const y1 = Math.ceil((top + h - rect.top) * sy) / sy + rect.top;
        ctx.fillRect(x0, y0, x1 - x0, y1 - y0);
      } else ctx.fillRect(left, top, w, h);
    } else if (m.tool === "rect") {
      ctx.strokeRect(left, top, w, h);
    } else if (m.tool === "text") {
      ctx.font = "bold 20px sans-serif";
      ctx.fillText(m.text ?? "", x, y);
    } else {
      const angle = Math.atan2(dy, dx);
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.lineTo(m.end.x, m.end.y);
      ctx.moveTo(m.end.x - 12 * Math.cos(angle - Math.PI / 6), m.end.y - 12 * Math.sin(angle - Math.PI / 6));
      ctx.lineTo(m.end.x, m.end.y);
      ctx.lineTo(m.end.x - 12 * Math.cos(angle + Math.PI / 6), m.end.y - 12 * Math.sin(angle + Math.PI / 6));
      ctx.stroke();
    }
    ctx.restore();
  }
  ctx.restore();
}

export async function rasterizeQuickMarks(src: string, marks: QuickMark[], rect: Rect): Promise<Uint8Array> {
  const image = new Image();
  image.crossOrigin = "anonymous";
  image.src = src;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas unavailable");
  ctx.drawImage(image, 0, 0);
  drawQuickMarks(ctx, marks, rect, canvas.width, canvas.height);
  const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob(b => b ? resolve(b) : reject(new Error("PNG export failed")), "image/png"));
  return new Uint8Array(await blob.arrayBuffer());
}
