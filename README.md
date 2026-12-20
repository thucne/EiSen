# EiSen

Fast screen capture, annotation, pins, manual scrolling, and offline OCR/QR for **macOS** and **Windows**. Built with **Tauri v2**, **Rust**, and **SvelteKit**. Fully local — no telemetry, no account, and no network calls for capture, editing, library indexing, or OCR.

> **Mac first.** I built EiSen for my Mac, because I couldn't find a free screenshot app that was good enough. A Mac is also all I have to test on, so the Windows version is built and packaged automatically, and I haven't been able to try it on a real Windows PC. It may have bugs; please [open an issue](https://github.com/thucne/EiSen/issues) if you find one.

---

## Install & use

1. **Mac (`2.0.0`):** Supports macOS 11 or later on Apple Silicon. Download the signed, notarized DMG from [EiSen](https://eisen.a302.link/download/mac). Floating thumbnail, capture previous region (`Ctrl+Shift+2`), full-screen shortcut (`Ctrl+Shift+3`), and Window Picker shadow are macOS features.
2. **Windows (`1.2.1` Store / `2.0.0` direct NSIS):** Supports x64 PCs running Windows 10 version 2004 or later or Windows 11. Install via the [Microsoft Store](https://apps.microsoft.com/detail/9NRLQNXFVBF8) (currently live at **v1.2.1** until **v2.0.0** completes Store certification) or use the [direct NSIS installer](https://eisen.a302.link/download/windows) targeting **v2.0.0**.
3. **Windows direct-download & update note:** The GitHub/website NSIS fallback is unsigned. SmartScreen may show **Unknown publisher** or **Windows protected your PC**, and managed devices may block it. Verify the published `.sha256` sidecar before running. Direct macOS DMG and Windows NSIS builds include a signed in-app updater (`latest.json`, Minisign-verified, toggleable in Settings); Microsoft Store MSIX builds disable and compile out this updater so updates come exclusively from the Microsoft Store.
4. **Menu bar / System tray:** There is **no Dock / Taskbar icon** by default. Look for the EiSen icon in the **menu bar / system tray**: Capture now, Capture previous region (macOS), Settings…, History, Restore pinned windows, Check for updates… (direct builds only), Quit.
5. **Permissions & hotkeys:** On macOS, the first capture requires **Screen Recording** permission (`CGPreflightScreenCaptureAccess`; use the Hub banner to open System Settings, and relaunch if macOS caches the prior status). On Windows, capture works without an extra permission prompt. Default hotkey: double-tap Option (`⌥⌥`) on macOS (`⇧⇧`, `Cmd+Shift+4`, `Ctrl+Shift+4`, and `PrtSc` also supported), or `PrtScn` on Windows (automatically switches to `Ctrl + Shift + 5` if another app owns PrintScreen).
6. **Multi-monitor capture:** Freezes all active displays concurrently and aligns overlays across monitors (including mixed Retina and standard-DPI displays) with transparent dead-zone compositing.
7. **Capture Library (`history.json`):** Stores up to 5,000 items (default limit `500`, configurable in Library settings; pinned items are exempt from retention limits). On first launch with no `history.json`, EiSen imports recent `EiSen_*.png` files from `save_dir`. Removing an item or hitting retention limits never deletes your saved PNGs in `save_dir`; use **Move to Trash** to send a saved PNG to the OS Trash.

---

## Features

- **Capture overlay & Quick Annotations:** Adjustable multi-monitor crop; draw **Arrow (`A`)**, **Rectangle (`R`)**, **Redact (`K`)**, **Text (`T`)**, or **Highlight (`H`)** with Undo/Redo (`Cmd/Ctrl+Z`, `Shift+Cmd/Ctrl+Z` / `Cmd/Ctrl+Y`) directly in the overlay, then Copy (`Enter`/`C`), Save (`S`), Edit (`E`), OCR (`O`), Pin (`P`), or Scroll (`↕`).
- **Window Picker & Capture Timer:** Press `W` in the overlay before selecting to capture a specific window (Transparency and fixed-pixel Trim title bar on both platforms; Shadow on macOS), or trigger a **3 / 5 / 10 s** delayed capture from the Hub header.
- **Floating thumbnail (macOS):** Click to edit, pin to screen, drag the PNG into another app, swipe right / two-finger swipe to dismiss, or configure duration (`1.5s`, `3s`, `5s`, `8s`) or disable it in Settings.
- **Always-on-top Pins:** Pin from the overlay (`P`) or macOS thumbnail into frameless floating windows (`40–8192 px` proportional resize, drag to move, opacity slider `0.1–1.0`, Edit / double-click, Copy, Close, and **Pass clicks** with tray **Restore pinned windows**).
- **Manual Scrolling Capture:** Select a region (`≥ 12×24 px`) and click `↕` to open the compact scroll control bar, manually scroll, click **`+ Add frame`** as needed, and **`Finish`** to stitch and open in the Editor. Strictly manual — no background polling or synthetic scrolling.
- **Editor, Appearance & Import:** 14 tools (`Select`, `Crop`, `Numbered Step`, `Rectangle`, `Ellipse`, `Highlight`, `Blur`, `Redact` with Solid / Stripes / Crosshatch / Mosaic + dedicated color picker, `Arrow`, `Text`, `Pen` with Off/Medium/High smoothing, `Pen Arrow`, `Eraser`, `Eyedropper` with 11×11 pixel loupe), `10%–500%` wheel/pinch zoom & Fit, **Appearance** framing (Gradient, Solid, or custom Image background, padding, rounded corners, shadow, aspect ratios, named presets, Keep editor open), and PNG/JPEG import via button, Paste (`Cmd/Ctrl+V` in Hub), or drag-and-drop (up to `96 MiB` / `64 MP`).
- **Interactive OCR & QR (`OCR+`) & Quick OCR:** 100% offline via Apple Vision (macOS), `Windows.Media.Ocr` (Windows), and local `rqrr` QR decoding. Quick `OCR` copies text straight to clipboard (respecting Editor crop and Redact); `OCR+` shows clickable bounding boxes for text & QR codes, formats as Text / Code / TSV Table, and pre-selects lines matching sensitive-pattern regexes for one-click Redact.
- **Local Capture Library, Settings & Optional Indexing:** Filter by text, source app (`source_app`), collection, date range, Favorites, or Pinned items (`Cmd/Ctrl+K` quick palette). Includes optional **Search text in saved captures** (off by default; local SQLite FTS5 index `library-index.sqlite3`, deleted when turned off), optional **Remember copy-only captures** (off by default; stored in app data `clipboard-history/`, never OCR-indexed), **Pause capture history**, **Excluded apps**, customizable `{date}` / `{time}` filename templates, and retention caps (`maxItems`, `maxAgeDays`, `maxSizeMib`).

---

## Keyboard shortcuts

- **Global capture:** `⌥⌥` (default macOS), `PrtScn` / `Ctrl+Shift+5` (Windows), `Ctrl+Shift+2` previous region (macOS), `Ctrl+Shift+3` full-screen cursor display (macOS).
- **Overlay:** Drag to select (`Shift` square, `Space` pan), `Arrow` / `Shift+Arrow` nudge `1 px` / `10 px`, `W` Window Picker (before selection), `A`/`R`/`K`/`T`/`H` quick marks, `Cmd/Ctrl+Z` & `Shift+Cmd/Ctrl+Z` / `Cmd/Ctrl+Y` undo/redo, `P` Pin, `O` OCR, `S` Save, `E` Edit, `Enter` / `C` / double-click Copy, `?` help, `Esc` / right-click cancel.
- **Editor:** `V` Select, `G` Crop (`Enter` apply, `Esc` cancel), `S` Step, `R` Rectangle, `E` Ellipse, `H` Highlight, `B` Blur, `K` Redact, `A` Arrow, `T` Text, `P` Pen, `F` Pen Arrow, `X`/`D` Eraser, `I` Eyedropper (`C` copy HEX), `[` / `]` size down/up, `Arrow` / `Shift+Arrow` nudge `1 px` / `10 px`, `+`/`-`/`0` zoom & fit, `Cmd/Ctrl+Z` & `Shift+Cmd/Ctrl+Z` undo/redo, `Cmd/Ctrl+C` Copy, `Cmd/Ctrl+S` Save, `Shift+Cmd/Ctrl+C` Copy & Save, `Delete`/`Backspace` delete, `Esc` close popovers / cancel / deselect / close.
- **Capture Library:** `Cmd/Ctrl+K` search palette, `Cmd/Ctrl+V` paste image, `↑`/`↓` select, `Space` preview, `Enter` copy, `E` edit.

---

## Honest limitations

- **Windows testing & Store version:** Windows artifacts are CI-built without physical Windows GUI verification yet (`docs/WINDOWS_VERIFICATION.md` remains `PENDING`); unsigned direct NSIS builds trigger SmartScreen; Microsoft Store stays live at **v1.2.1** until **v2.0.0** finishes Store certification.
- **No screen recording & no auto-scrolling:** EiSen does not record video or GIFs. Scrolling capture is strictly manual (`+ Add frame`), capped at `32,768 px` height / `48 MP`, and requires unambiguous non-repeating overlap without stationary headers covering the region.
- **OCR & sensitive-pattern detection:** Relies on OS engines (`Windows.Media.Ocr` requires matching Windows profile language packs; macOS non-Latin language auto-detection requires macOS 13+); blurry, small, or rotated text and tiny/skewed QR codes may be missed. `OCR+` sensitive-line pre-selection uses regex heuristics and never guarantees full redaction — always review before redacting or sharing.
- **App exclusions.** EiSen compares app names without regard to case. For regions it checks the foreground app and overlapping excluded window bounds at capture start. Occluded windows can cause a match. Window capture uses the selected app. Reopened images retain known provenance. Imports, unidentified windows and changes during scrolling may escape detection. Pause history for sensitive work.
- **Storage & privacy:** Temporary session PNGs (`$TMPDIR/eisen/` or `%TEMP%\eisen\`), saved PNGs, `history.json`, and optional `library-index.sqlite3` / `clipboard-history/` are unencrypted at rest. See [PRIVACY.md](PRIVACY.md) for full details.

---

## Tech stack

- **Frontend:** Svelte 5 / SvelteKit, TypeScript, Vanilla CSS, Lucide icons, Vitest.
- **Backend:** Rust and Tauri v2 with platform adapters: macOS AppKit bindings and ScreenCaptureKit with a `screencapture` fallback, plus Windows `xcap` and `Windows.Media.Ocr`; SQLite FTS5 (`rusqlite`) for opt-in local search and `rqrr` for local QR decoding.

---

## Develop

Use Node.js `v22+` (`npm v10+`) and the current stable Rust toolchain used by CI.

- **macOS development:** install Xcode Command Line Tools (`xcode-select --install`) and grant Screen Recording permission for `tauri dev`.
- **Windows development:** use the Rust MSVC toolchain with the Windows desktop build tools and SDK.

```bash
npm --prefix app install
npm --prefix app run tauri dev
```

### Testing & verification

```bash
# Run all checks (Svelte check, Vitest suite, and Rust Clippy)
npm --prefix app run check:all

# Run Rust core tests
cargo test --manifest-path app/src-tauri/Cargo.toml

# Run Rust linter
cargo clippy --manifest-path app/src-tauri/Cargo.toml -- -D warnings

# Run Svelte & TypeScript typecheck
npm --prefix app run check

# Run Frontend unit test suite
npm --prefix app test
```

### Project structure

```
EiSen/
├── app/
│   ├── src/                  # SvelteKit frontend (routes, editor, overlay, library)
│   │   ├── lib/              # Geometry math, stores, elements, library, IPC API
│   │   └── routes/           # Hub, Overlay, Editor, Pin, Scroll, Feedback, Settings
│   ├── src-tauri/            # Rust backend (Tauri v2 application core)
│   │   ├── src/core/         # Capture orchestrator, compositor, output, history, hotkeys, tray, updater
│   │   ├── src/domain/       # Configuration, display/region geometry, path guard, naming, thumbnails
│   │   ├── src/platform/     # macOS adapter (Vision / SCK / screencapture) & Windows adapter (xcap / WinRT OCR)
│   │   └── src/              # Library index (SQLite FTS5), pins, manual scroll, OCR/QR recognition, tools
│   └── package.json
├── landing/                  # Astro site for eisen.a302.link
├── docs/                     # Release runbook (docs/RELEASE.md) & Windows matrix (docs/WINDOWS_VERIFICATION.md)
├── scripts/                  # Branding generators, MSIX packaging, and local macOS release
├── PRIVACY.md
├── LICENSE
└── README.md
```

---

## License

[MIT](LICENSE).
