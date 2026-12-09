# Privacy

EiSen is a **local macOS and Windows app**. It does not send captures, OCR text, settings, or usage data to the authors or to any third-party service.

## What EiSen stores on your device

**Screen capture.** On macOS, Screen Recording permission is required to capture pixels outside EiSen. EiSen does not show a system permission prompt; you grant access in System Settings → Privacy & Security → Screen Recording. On Windows, capture works without a special capture-permission prompt. Captured images **are written to disk** on both platforms.

**Temp session files.** While you crop and annotate, EiSen writes PNGs under `$TMPDIR/eisen/` on macOS or `%TEMP%\eisen\` on Windows. Those files are removed when the capture finishes or when the app starts and sweeps leftovers. On macOS, the floating thumbnail keeps a copy of the latest result in `$TMPDIR/eisen/preview/` until it closes or the next capture begins. The previous capture region is kept in memory only. On macOS, EiSen applies owner-only Unix permissions to the session directory and files. On Windows, access is governed by the operating system's temporary-directory ACLs. Session files are not encrypted.

**Saved captures.** If you Save (or copy-and-save), a PNG is written to the folder you chose in Settings (`save_dir`). The default is your Desktop folder when it exists. Those files are ordinary PNGs you own. EiSen does not encrypt them at rest. Removing an item from the in-app History gallery does **not** delete the file on disk.

**Capture History.** In v1.0.1, EiSen keeps up to 50 saved capture paths in History across relaunches. The path list and gallery removals are stored locally in `history.json` beside `config.json`. On the first launch after upgrading, EiSen imports up to 50 newest `EiSen_*.png` files from the configured save folder. History refreshes when the hub opens and after EiSen saves a capture. Removing an item from the gallery keeps it removed from History but does **not** delete its PNG.

**Settings.** Language, save folder, hotkey, “launch at login”, sound, floating thumbnail, pen smoothing, and automatic update-check preferences are stored in `config.json` inside the OS-specific application config directory. On direct DMG and NSIS installs (outside Microsoft Store), the updater also stores a plain Unix-epoch timestamp in `last-update-check` in the same config directory to throttle automatic checks to once per day. Launch-at-login uses local OS startup registration, not a network service.

**OCR.** OCR in the overlay and the editor runs **on-device**: Apple Vision on macOS and Windows.Media.Ocr on Windows. Recognized text stays on your device unless you copy it yourself.

## What EiSen does not do

- No analytics or telemetry.
- No crash-reporter that phones home.
- No account, cloud sync, or remote OCR.

**Software updates.** Direct macOS DMG and Windows NSIS installations include a signed in-app updater that reads `https://github.com/thucne/EiSen/releases/latest/download/latest.json` daily on startup (when enabled in Settings, `auto_check_updates`, default on) or when you explicitly click “Check for updates…”. Update packages are verified locally with EiSen's Minisign public key before installation, and nothing is downloaded or installed until you confirm. You can turn off daily checks in Settings at any time. Microsoft Store MSIX installations compile out and disable the in-app updater completely because updates are handled by the Microsoft Store.

All screen captures, edits, redactions, history, and on-device OCR stay 100% local and make **no outbound network requests**.

On macOS, `tauri dev` and a notarized `.app` are different code identities. A Screen Recording grant for one does not automatically apply to the other. Windows does not use this macOS permission flow.

## Contact

Questions or corrections: [GitHub issues](https://github.com/thucne/EiSen/issues) on this repository.
