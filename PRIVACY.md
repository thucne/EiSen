# Privacy

EiSen is a **local macOS and Windows app**. It does not send captures, OCR text, QR payloads, library metadata, settings, or usage data to the authors or to any third-party service.

## What EiSen stores on your device

**Screen capture permissions.** On macOS, Screen Recording permission is required to capture pixels outside EiSen. EiSen does not show a system permission prompt (`CGPreflightScreenCaptureAccess`); you grant access in System Settings → Privacy & Security → Screen Recording. `tauri dev` and a notarized `.app` are different code identities, so a Screen Recording grant for one does not apply to the other, and granting while EiSen runs may require a relaunch. On Windows, capture works without a special capture-permission prompt. Captured images **are written to disk** on both platforms.

**Temp session files & pins.** While you capture, crop, annotate, import, window-capture, manually scroll, or run OCR/QR, EiSen writes unencrypted PNGs under `$TMPDIR/eisen/` on macOS or `%TEMP%\eisen\` on Windows (including temporary `eisen-pin-*.png` files for always-on-top pinned windows, `eisen-frame-*` / `eisen-slice-*` during manual scrolling, `eisen-marks-*` for quick overlay annotations, and `eisen-ocr-*` for OCR/QR). Temp files are removed when an operation finishes or closes, and leftovers are swept on app startup (including legacy `eisen-*.png` files directly in `$TMPDIR` / `%TEMP%`). On macOS, the floating thumbnail keeps a copy in `$TMPDIR/eisen/preview/` until it closes, any native file drag completes, or the next capture begins. The previous capture region and active manual-scrolling strip are kept in memory only. On macOS, EiSen applies owner-only Unix permissions (`0700` on `$TMPDIR/eisen/`, `0600` on files). On Windows, access is governed by the OS temporary-directory ACLs. Session files are not encrypted.

**Saved captures.** When you Save (or Copy & Save), an ordinary unencrypted PNG is written to the folder you chose in Settings (`save_dir`, defaulting to your Desktop when present — using Windows known-folder APIs on Windows for redirected Desktops) with your filename template (default `EiSen_{date}_{time}.png`).

**Capture Library, source app, and retention (`history.json`).** Beside `config.json`, EiSen stores your Capture Library index in `history.json` (format version 2; compatible with v1 snapshots): saved PNG paths, file size/mtime versions, timestamps, favorites, pins, collections (up to 200), optional **source app** name (the frontmost app name at capture start or chosen Window Picker app name, up to 240 chars), and Library settings (`maxItems` default `500` up to `5,000`, optional `maxAgeDays`, optional `maxSizeMib`, `privateMode`, `excludedApps`, `rememberCopies`, `ocrEnabled`). On first launch with no `history.json`, EiSen imports recent `EiSen_*.png` files from `save_dir`.
- **Retention & removal:** Retention limits (`maxItems`, `maxAgeDays`, `maxSizeMib`) prune unpinned entries newest-first (**pinned** entries are exempt) and **never delete user-saved PNGs in `save_dir`**. Clicking **Remove from Library** only removes the Library entry (and its cached thumbnails and OCR index row). Only explicit **Move to Trash** sends a saved PNG to the system Trash.
- **Pause capture history (`privateMode`):** Stops recording new saved/copied entries, managed copies, and background OCR indexing. Manual Save/Copy still writes the file/clipboard output you asked for.
- **Excluded apps (`excludedApps`, up to 200 entries):** Skips Library recording and OCR indexing when `source_app` matches (case-insensitive exact match on the trimmed name).

**Optional managed clipboard copies (`rememberCopies`, off by default).** When enabled (and not paused or excluded), Copy actions write a PNG copy (up to 128 MiB, `0600` on Unix) under the OS app local data directory (`clipboard-history/`). Managed copies are **never OCR-indexed** and, unlike user-saved files in `save_dir`, are deleted from disk when removed from the Library, pruned by retention, or trashed.

**Optional local OCR search index (`ocrEnabled`, off by default).** When enabled in Library settings (and not paused), EiSen runs on-device OCR in the background on eligible user-saved PNGs (never managed copies or excluded apps) and stores normalized, accent-folded text (up to 100,000 chars per image) in `library-index.sqlite3` beside `config.json` (`0600` on Unix, `PRAGMA secure_delete=ON`). The index is strictly derived: edited files, removed/pruned items, and excluded apps are pruned automatically, and turning **Search text in saved captures** off deletes `library-index.sqlite3` from disk.

**Thumbnail cache.** EiSen caches downscaled Library thumbnails (`440 px` / `1600 px` PNGs) in the OS app cache directory (`thumbnails/`) and prunes stale thumbnails when entries leave the Library or files change.

**Settings & Editor preferences.** Language, save folder, filename template, “launch at login” (local OS startup registration, no network service), hotkey, sounds, floating thumbnail & duration, pen smoothing, and `auto_check_updates` are stored in `config.json` inside the OS app config directory. On direct DMG and NSIS installs (outside Microsoft Store), the updater stores a plain Unix-epoch timestamp in `last-update-check` in the same directory to throttle daily checks. The Editor WebView stores “Keep editor open” (`eisen.editor.keepOpen`) and saved Appearance presets (`eisen.editor.appearance.presets`, including any custom background image data URLs you save into a preset) in local WebView `localStorage`.

**Interactive OCR & QR.** Quick `OCR` and interactive `OCR+` run **100% on-device**: Apple Vision on macOS, `Windows.Media.Ocr` on Windows, and local `rqrr` QR code decoding. In the Editor, OCR/QR reads only the rendered export snapshot (respecting crop and opaque Redact blocks). Recognized text and QR payloads stay on your device unless you copy them yourself.

## Honest limitations (OCR & exclusions)

- **OCR & sensitive-line detection:** Text recognition depends on OS engines (Windows requires installed Windows user-profile language packs; macOS non-Latin auto-detection requires macOS 13+). Small, blurry, rotated, or low-contrast text and small/skewed QR codes can be missed or misread. `OCR+` sensitive-line pre-selection uses local regex patterns only; always review before redacting or sharing.
- **App exclusions.** EiSen compares app names without regard to case. For regions it checks the foreground app and overlapping excluded window bounds at capture start. Occluded windows can cause a match. Window capture uses the selected app. Reopened images retain known provenance. Imports, unidentified windows and changes during scrolling may escape detection. Pause history for sensitive work.

## What EiSen does not do

- No analytics, telemetry, or crash reporter that phones home.
- No account, cloud sync, or remote OCR.
- **No outbound network requests** for capture, quick annotations, pins, manual scrolling, editing, Library indexing, OCR/QR, or settings.

**Software updates.** Direct macOS DMG and Windows NSIS installations include a signed in-app updater that reads `https://github.com/thucne/EiSen/releases/latest/download/latest.json` daily on startup (when enabled in Settings, `auto_check_updates`, default on) or when you explicitly click “Check for updates…”. Update packages are verified locally with EiSen's Minisign public key before installation, and nothing is downloaded or installed until you confirm. You can turn off daily checks in Settings at any time. Microsoft Store MSIX installations compile out and disable the in-app updater completely because updates are handled by the Microsoft Store.

## Contact

Questions or corrections: [GitHub issues](https://github.com/thucne/EiSen/issues) on this repository.
