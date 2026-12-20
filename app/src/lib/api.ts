import { invoke } from "@tauri-apps/api/core";

export type Lang = "En" | "Vi";

export type HotkeyPreset =
  | "DoubleOption"
  | "DoubleShift"
  | "CmdShift4Mac"
  | "CtrlShift4Mac"
  | "PrtScMac"
  | "PrtScnWin"
  | "CtrlShift5Win";

export type PenSmoothing = "Off" | "Medium" | "High";

export interface AppConfig {
  lang: Lang;
  save_dir: string;
  filename_template?: string;
  launch_at_login: boolean;
  hotkey: HotkeyPreset;
  play_sounds: boolean;
  show_thumbnail: boolean;
  thumbnail_duration: number;
  pen_smoothing: PenSmoothing;
  auto_check_updates?: boolean;
}

export interface UpdateInfo {
  version: string;
  notes: string | null;
}

export type UpdaterState =
  | "idle"
  | "checking"
  | "available"
  | "up_to_date"
  | "downloading"
  | "installing"
  | "error";

export interface UpdaterStatus {
  supported: boolean;
  state: UpdaterState;
  update: UpdateInfo | null;
  error: string | null;
  progress: number | null;
}

export interface LogicalRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface CaptureSession {
  path: string;
  rect: LogicalRect;
  scale: number;
}

export interface SaveResult {
  path: string;
}

/**
 * Confirm a finished action in the feedback window. A failure here never
 * fails the action it reports on, so it is only logged.
 */
export async function showFeedback(
  message: string,
  kind: "ok" | "err" = "ok",
  path: string | null = null,
): Promise<void> {
  try {
    await invoke("cmd_show_feedback", { message, kind, path });
  } catch (err) {
    console.error("cmd_show_feedback failed:", err);
  }
}

export function hideFeedback(feedbackId: number, preview: string | null): Promise<void> {
  return invoke("cmd_hide_feedback", { feedbackId, preview });
}

export function startPreviewDrag(feedbackId: number, preview: string): Promise<void> {
  return invoke("cmd_start_preview_drag", { feedbackId, preview });
}

export function revealPath(path: string): Promise<void> {
  return invoke("cmd_reveal_path", { path });
}

/**
 * Begin a new capture session and display the overlay.
 */
export function beginCapture(): Promise<string> {
  return invoke("cmd_begin_capture");
}

/**
 * Commit a selected region from the overlay.
 */
export function commitRegion(
  rect: LogicalRect,
  openEditor: boolean = false,
  sessionId?: string,
  anchorDisplayId?: string,
): Promise<CaptureSession> {
  return invoke("cmd_commit_region", {
    rect,
    openEditor,
    ...(sessionId ? { sessionId } : {}),
    ...(anchorDisplayId ? { anchorDisplayId } : {}),
  });
}

/**
 * Cancel the active capture session and hide overlay.
 */
export function cancelCapture(): Promise<void> {
  return invoke("cmd_cancel_capture");
}

/**
 * Read the current app configuration.
 */
export function getConfig(): Promise<AppConfig> {
  return invoke("cmd_get_config");
}

/**
 * Save updated app configuration.
 */
export function setConfig(cfg: AppConfig): Promise<AppConfig> {
  return invoke("cmd_set_config", { cfg });
}

/**
 * Reset app configuration to factory defaults.
 */
export function resetConfig(): Promise<AppConfig> {
  return invoke("cmd_reset_config");
}

/**
 * Retrieve the last captured session.
 */
export function getLastCapture(): Promise<CaptureSession> {
  return invoke("cmd_get_last_capture");
}

/** The editor's pinned copy, which a new capture will not delete. */
export function getEditorSession(): Promise<CaptureSession> {
  return invoke("cmd_get_editor_session");
}

/** Replace the editor pin with the current capture. */
export function adoptEditorSession(): Promise<CaptureSession> {
  return invoke("cmd_adopt_editor_session");
}

/**
 * Open the captured image in the Editor window.
 */
export function openInEditor(path: string): Promise<void> {
  return invoke("cmd_open_in_editor", { path });
}

/**
 * Copy the raw capture to clipboard.
 */
export function copy(): Promise<void> {
  return invoke("cmd_copy");
}

/**
 * Save the raw capture to disk.
 */
export function save(): Promise<SaveResult> {
  return invoke("cmd_save");
}

/**
 * Copy and save the raw capture.
 */
export function copyAndSave(): Promise<SaveResult> {
  return invoke("cmd_copy_and_save");
}

/** Copy the pinned editor image, not the live capture. */
export function copyEditor(): Promise<void> {
  return invoke("cmd_copy_editor");
}

/** Save the pinned editor image, not the live capture. */
export function saveEditor(): Promise<SaveResult> {
  return invoke("cmd_save_editor");
}

/** Copy and save the pinned editor image. */
export function copyAndSaveEditor(): Promise<SaveResult> {
  return invoke("cmd_copy_and_save_editor");
}

/**
 * Copy rendered PNG byte array to system clipboard.
 */
export function copyBytes(bytes: Uint8Array): Promise<void> {
  return invoke("cmd_copy_bytes", { bytes });
}

/**
 * Save rendered PNG byte array to disk.
 */
export function saveBytes(bytes: Uint8Array): Promise<SaveResult> {
  return invoke("cmd_save_bytes", { bytes });
}

/**
 * Copy and save rendered PNG byte array simultaneously.
 */
export function copyAndSaveBytes(bytes: Uint8Array): Promise<SaveResult> {
  return invoke("cmd_copy_and_save_bytes", { bytes });
}

/**
 * Copy an allowed capture file to the clipboard (hub gallery cards).
 */
export function copyPath(path: string): Promise<void> {
  return invoke("cmd_copy_path", { path });
}

/**
 * Extract text from the active capture using native OCR.
 */
export function extractText(): Promise<string> {
  return invoke("cmd_extract_text");
}

/** Extract text from the editor's pinned image using native OCR. */
export function extractEditorText(): Promise<string> {
  return invoke("cmd_extract_editor_text");
}

/**
 * Extract text from a rendered PNG, such as the editor's cropped and redacted result.
 */
export function extractTextBytes(bytes: Uint8Array): Promise<string> {
  return invoke("cmd_extract_text_bytes", { bytes });
}

/**
 * Get (and cache) a thumbnail path for a capture image.
 */
export function getThumbnail(path: string): Promise<string> {
  return invoke("cmd_get_thumbnail", { path });
}

/**
 * Get the persisted capture gallery (newest first).
 */
export function getHistory(): Promise<string[]> {
  return invoke("cmd_get_history");
}

/**
 * Remove a capture from the session gallery (the file on disk is untouched).
 */
export function removeHistory(path: string): Promise<void> {
  return invoke("cmd_remove_history", { path });
}

/**
 * Non-prompting macOS Screen Recording permission probe.
 */
export function screenPermission(): Promise<boolean> {
  return invoke("cmd_screen_permission");
}

/**
 * Open System Settings on Privacy & Security → Screen Recording.
 */
export function openScreenSettings(): Promise<void> {
  return invoke("cmd_open_screen_settings");
}

/**
 * Return the compiled application version string (e.g. "0.1.1").
 */
export function getAppVersion(): Promise<string> {
  return invoke("cmd_get_app_version");
}

/**
 * Play a sound effect if sounds are enabled in config.
 */
export function playSound(effect: "shutter" | "copy" | "save"): Promise<void> {
  return invoke("cmd_play_sound", { effect });
}

/**
 * Snapshot whether the in-app updater is active on this build/install and its
 * latest check/download state.
 */
export function getUpdaterStatus(): Promise<UpdaterStatus> {
  return invoke("cmd_updater_status");
}

/**
 * Query GitHub Releases for a signed EiSen update.
 */
export function checkForUpdate(): Promise<UpdaterStatus> {
  return invoke("cmd_check_for_update");
}

/**
 * Download, verify, install the available update, and restart EiSen.
 */
export function installUpdate(): Promise<void> {
  return invoke("cmd_install_update");
}
