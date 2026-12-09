#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const faviconPath = path.join(root, "landing/public/favicon.svg");
const faviconSvg = readFileSync(faviconPath, "utf8");

const defsMatch = faviconSvg.match(/<defs>([\s\S]*?)<\/defs>/);
const bodyMatch = faviconSvg.match(/<\/defs>([\s\S]*?)<\/svg>/);
if (!defsMatch || !bodyMatch) {
  throw new Error("Could not extract defs and mark body from landing/public/favicon.svg");
}

const iconDefs = defsMatch[1].trim();
const iconBody = bodyMatch[1].trim();

const variants = [
  {
    out: path.join(root, "landing/public/og-en.png"),
    title: "EiSen — Free Screen Capture & OCR for Mac & Windows",
    badge: "FREE · MIT OPEN SOURCE",
    line1: "Capture, redact, and",
    line2: "OCR offline — for free.",
    subtitle: "Multi-monitor capture & annotation for Mac & Windows.",
    chips: ["macOS & Windows", "Multi-Monitor", "On-Device OCR", "Zero Telemetry"],
    overlayTitle: "EiSen — Capture & Editor",
    cropLabel: "1920 × 1080 px",
    stepLabel: "Redact secrets before sharing",
    ocrTag: "On-Device OCR • Copied",
    ocrText: "Error 502: upstream timed out",
    actions: ["Step", "Redact", "Blur", "OCR", "Copy"],
  },
  {
    out: path.join(root, "landing/public/og-vi.png"),
    title: "EiSen — Chụp Màn Hình & OCR Miễn Phí Cho Mac & Windows",
    badge: "MIỄN PHÍ · MÃ NGUỒN MỞ MIT",
    line1: "Chụp ảnh, che kín và",
    line2: "OCR offline — miễn phí.",
    subtitle: "Chụp kéo xuyên nhiều màn hình cho Mac & Windows.",
    chips: ["macOS & Windows", "Đa màn hình", "OCR trên máy", "0 Telemetry"],
    overlayTitle: "EiSen — Chụp & Chú Thích",
    cropLabel: "1920 × 1080 px",
    stepLabel: "Che bí mật trước khi gửi",
    ocrTag: "OCR tại máy • Đã chép",
    ocrText: "Error 502: upstream timed out",
    actions: ["Bước", "Che", "Mờ", "OCR", "Chép"],
  },
];

function escapeXml(str) {
  return str
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function buildOgSvg(v) {
  const fontSans = "'Helvetica Neue', Arial, sans-serif";
  const fontMono = "'Menlo', 'Monaco', monospace";

  const chipCoords = [
    { x: 72, y: 410, w: 222 },
    { x: 308, y: 410, w: 186 },
    { x: 72, y: 462, w: 196 },
    { x: 282, y: 462, w: 194 },
  ];

  const chipsMarkup = v.chips
    .map((label, idx) => {
      const c = chipCoords[idx];
      return `
      <rect x="${c.x}" y="${c.y}" width="${c.w}" height="38" rx="19" fill="#181B28" stroke="#2D334D" stroke-width="1.5"/>
      <circle cx="${c.x + 20}" cy="${c.y + 19}" r="4.5" fill="${idx % 2 === 0 ? "#38BDF8" : "#818CF8"}"/>
      <text x="${c.x + 34}" y="${c.y + 25}" font-family="${fontSans}" font-size="16" font-weight="600" fill="#E2E8F0">${escapeXml(label)}</text>`;
    })
    .join("");

  return `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="630" viewBox="0 0 1200 630">
  <title>${escapeXml(v.title)}</title>
  <defs>
    ${iconDefs}
    <radialGradient id="og-glow-indigo" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="translate(140 80) scale(560 440)">
      <stop offset="0%" stop-color="#6366F1" stop-opacity="0.34"/>
      <stop offset="100%" stop-color="#6366F1" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="og-glow-cyan" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="translate(1080 560) scale(520 420)">
      <stop offset="0%" stop-color="#06B6D4" stop-opacity="0.26"/>
      <stop offset="100%" stop-color="#06B6D4" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="og-card-bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#191C2B"/>
      <stop offset="100%" stop-color="#11131E"/>
    </linearGradient>
    <linearGradient id="og-primary-pill" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#6366F1"/>
      <stop offset="100%" stop-color="#9333EA"/>
    </linearGradient>
    <pattern id="redact-stripes" width="14" height="14" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
      <rect width="14" height="14" fill="#F97316"/>
      <rect width="7" height="14" fill="#EA580C"/>
    </pattern>
  </defs>

  <!-- Base canvas & ambient glow -->
  <rect width="1200" height="630" fill="#0F1015"/>
  <rect width="1200" height="630" fill="url(#og-glow-indigo)"/>
  <rect width="1200" height="630" fill="url(#og-glow-cyan)"/>

  <!-- Subtle outer hairline frame -->
  <rect x="20" y="20" width="1160" height="590" rx="28" fill="none" stroke="#FFFFFF" stroke-opacity="0.07" stroke-width="1.5"/>

  <!-- Top Brand Header -->
  <g transform="translate(72 64) scale(0.072)">
    ${iconBody}
  </g>
  <text x="164" y="106" font-family="${fontSans}" font-size="38" font-weight="800" fill="#F8FAFC" letter-spacing="-0.8">EiSen</text>
  <rect x="164" y="122" width="${v.badge.length * 9 + 28}" height="28" rx="14" fill="#10B981" fill-opacity="0.14" stroke="#10B981" stroke-opacity="0.4" stroke-width="1"/>
  <text x="178" y="141" font-family="${fontMono}" font-size="13" font-weight="700" fill="#6EE7B7">${escapeXml(v.badge)}</text>

  <!-- Hero Headline & Subtitle -->
  <text x="72" y="232" font-family="${fontSans}" font-size="48" font-weight="800" fill="#FFFFFF" letter-spacing="-1">${escapeXml(v.line1)}</text>
  <text x="72" y="294" font-family="${fontSans}" font-size="48" font-weight="800" fill="#A5B4FC" letter-spacing="-1">${escapeXml(v.line2)}</text>
  <text x="72" y="352" font-family="${fontSans}" font-size="22" font-weight="500" fill="#CBD5E1">${escapeXml(v.subtitle)}</text>

  <!-- Feature Pills -->
  ${chipsMarkup}

  <!-- Domain & Repo Footer -->
  <circle cx="80" cy="558" r="5" fill="#10B981"/>
  <text x="96" y="564" font-family="${fontMono}" font-size="19" font-weight="700" fill="#F1F5F9">eisen.a302.link</text>
  <text x="292" y="564" font-family="${fontSans}" font-size="17" fill="#64748B">·</text>
  <text x="312" y="564" font-family="${fontMono}" font-size="17" fill="#94A3B8">github.com/thucne/EiSen</text>

  <!-- Right Product Preview Card -->
  <rect x="688" y="68" width="444" height="494" rx="22" fill="url(#og-card-bg)" stroke="#334155" stroke-width="1.5"/>
  <!-- Window Header -->
  <path d="M688 90 Q688 68 710 68 H1110 Q1132 68 1132 90 V116 H688 Z" fill="#1F2335"/>
  <line x1="688" y1="116" x2="1132" y2="116" stroke="#334155" stroke-width="1"/>
  <circle cx="716" cy="92" r="6" fill="#FF5F56"/>
  <circle cx="738" cy="92" r="6" fill="#FFBD2E"/>
  <circle cx="760" cy="92" r="6" fill="#27C93F"/>
  <text x="782" y="97" font-family="${fontSans}" font-size="14" font-weight="600" fill="#CBD5E1">${escapeXml(v.overlayTitle)}</text>

  <!-- Active Crop Selection Area -->
  <rect x="722" y="148" width="376" height="316" rx="10" fill="#0B0D14" stroke="#6366F1" stroke-width="2.5"/>
  <!-- Crop handles -->
  <rect x="716" y="142" width="12" height="12" rx="2" fill="#FFFFFF" stroke="#6366F1" stroke-width="2"/>
  <rect x="1092" y="142" width="12" height="12" rx="2" fill="#FFFFFF" stroke="#6366F1" stroke-width="2"/>
  <rect x="716" y="458" width="12" height="12" rx="2" fill="#FFFFFF" stroke="#6366F1" stroke-width="2"/>
  <rect x="1092" y="458" width="12" height="12" rx="2" fill="#FFFFFF" stroke="#6366F1" stroke-width="2"/>

  <!-- Size Badge -->
  <rect x="722" y="122" width="136" height="24" rx="6" fill="#0F1015" stroke="#475569" stroke-width="1"/>
  <text x="734" y="139" font-family="${fontMono}" font-size="12" font-weight="600" fill="#F8FAFC">${escapeXml(v.cropLabel)}</text>

  <!-- Mock Window Content: Step + Code + Redact + OCR -->
  <circle cx="758" cy="186" r="15" fill="#FF5500"/>
  <text x="753" y="192" font-family="${fontSans}" font-size="16" font-weight="800" fill="#FFFFFF">1</text>
  <rect x="784" y="170" width="286" height="32" rx="8" fill="#1E2235" stroke="#334155" stroke-width="1"/>
  <text x="798" y="191" font-family="${fontSans}" font-size="15" font-weight="600" fill="#F8FAFC">${escapeXml(v.stepLabel)}</text>

  <!-- Config / Redact Box -->
  <rect x="744" y="220" width="332" height="92" rx="10" fill="#131624" stroke="#262B40" stroke-width="1"/>
  <text x="762" y="246" font-family="${fontMono}" font-size="13" fill="#94A3B8">deploy.env</text>
  <text x="762" y="280" font-family="${fontMono}" font-size="14" fill="#CBD5E1">TOKEN =</text>
  <rect x="832" y="258" width="224" height="32" rx="6" fill="url(#redact-stripes)"/>
  <rect x="974" y="263" width="76" height="22" rx="4" fill="#0F1015" fill-opacity="0.82"/>
  <text x="984" y="278" font-family="${fontMono}" font-size="11" font-weight="700" fill="#FDBA74">REDACTED</text>

  <!-- On-device OCR Card -->
  <rect x="744" y="330" width="332" height="106" rx="12" fill="#182032" stroke="#0EA5E9" stroke-opacity="0.55" stroke-width="1.5"/>
  <circle cx="768" cy="358" r="5" fill="#10B981"/>
  <text x="782" y="363" font-family="${fontSans}" font-size="14" font-weight="700" fill="#38BDF8">${escapeXml(v.ocrTag)}</text>
  <rect x="762" y="378" width="296" height="40" rx="8" fill="#0F172A"/>
  <text x="776" y="403" font-family="${fontMono}" font-size="14" fill="#F1F5F9">${escapeXml(v.ocrText)}</text>

  <!-- Floating Mini Toolbar -->
  <rect x="734" y="486" width="352" height="46" rx="14" fill="#12141D" stroke="#334155" stroke-width="1.5"/>
  <text x="756" y="514" font-family="${fontSans}" font-size="14" font-weight="600" fill="#CBD5E1">${escapeXml(v.actions[0])}</text>
  <text x="814" y="514" font-family="${fontSans}" font-size="14" font-weight="700" fill="#FB923C">${escapeXml(v.actions[1])}</text>
  <text x="880" y="514" font-family="${fontSans}" font-size="14" font-weight="600" fill="#CBD5E1">${escapeXml(v.actions[2])}</text>
  <text x="936" y="514" font-family="${fontSans}" font-size="14" font-weight="600" fill="#38BDF8">${escapeXml(v.actions[3])}</text>
  <rect x="994" y="494" width="80" height="30" rx="9" fill="url(#og-primary-pill)"/>
  <text x="1034" y="514" text-anchor="middle" font-family="${fontSans}" font-size="14" font-weight="700" fill="#FFFFFF">${escapeXml(v.actions[4])}</text>
</svg>
`;
}

for (const v of variants) {
  const tmpSvg = `${v.out}.tmp.svg`;
  writeFileSync(tmpSvg, buildOgSvg(v), "utf8");
  try {
    execFileSync("rsvg-convert", ["-w", "1200", "-h", "630", tmpSvg, "-o", v.out], {
      stdio: "inherit",
    });
  } finally {
    rmSync(tmpSvg, { force: true });
  }
  console.log(`Generated ${path.relative(root, v.out)}`);
}
