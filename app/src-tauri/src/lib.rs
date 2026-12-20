pub mod core;
pub mod domain;
pub mod platform;
mod library;
mod pins;
mod tools;
mod scroll;
mod recognition;

use crate::core::capture::{self, CaptureOrchestrator, CaptureSession};
use crate::core::history::CaptureHistory;
use crate::core::output::{self, SaveResult};
use crate::core::sound::{self, SoundEffect};
use crate::core::{hotkey, tray};
use crate::domain::config::{self, AppConfig, Lang};
use crate::domain::naming;
use crate::domain::region::LogicalRect;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::GlobalShortcutExt;

#[derive(Default)]
struct HotkeyNotices {
    error: Option<String>,
    warning: Option<String>,
}

fn claim_capture_action(
    orchestrator: &CaptureOrchestrator,
) -> Result<capture::TriggerClaimGuard<'_>, String> {
    capture::TriggerClaimGuard::acquire(orchestrator)
        .ok_or_else(|| "another capture action is in progress".to_string())
}

/// Begin a capture session: captures the whole active display to a temp PNG,
/// shows the overlay window and emits `capture-ready` with the image path.
/// The hotkey and the tray's "Capture now" item use the same path.
#[tauri::command]
async fn cmd_begin_capture(app: tauri::AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || capture::begin_capture(&app))
        .await
        .map_err(|e| format!("capture task failed: {e}"))?
}

/// Signal that a dynamically created overlay window has finished mounting its event listeners.
#[tauri::command]
fn cmd_overlay_mounted(
    window: tauri::WebviewWindow,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) {
    orchestrator.mark_overlay_mounted(window.label());
}

/// Capture the selected region and return the resulting capture session.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn cmd_commit_region(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    rect: LogicalRect,
    open_editor: Option<bool>,
    hold_editor: Option<bool>,
    source_path: Option<String>,
    session_id: Option<String>,
    anchor_display_id: Option<String>,
) -> Result<CaptureSession, String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    if let Some(source_path) = source_path.as_deref() {
        orchestrator.require_capture_path(source_path)?;
    }
    let active_overlay_count = orchestrator
        .live_session()
        .map(|live| live.captures.len())
        .unwrap_or(1);
    // Hide all overlays synchronously BEFORE the compute: the user must get
    // immediate visual feedback that the selection was accepted.
    capture::hide_all_overlays(&app);
    let orch = Arc::clone(orchestrator.inner());
    let orch_for_ui = Arc::clone(&orch);
    // Only the decode/crop/encode is offloaded; UI follow-ups stay after the
    // await so error-path re-show and editor show keep their order.
    let finished = tauri::async_runtime::spawn_blocking(move || {
        orch.finish_anchored(
            rect,
            anchor_display_id.as_deref(),
            session_id.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("commit task failed: {e}"));
    match finished.and_then(|r| r.map_err(|e| e.to_string())) {
        Ok(session) => {
            if open_editor.unwrap_or(false) {
                sound::play(SoundEffect::Shutter, app_config(&app).play_sounds);
                show_editor(&app, &orch_for_ui).map_err(|e| e.to_string())?;
            } else if !hold_editor.unwrap_or(false) {
                resign_overlay_activation(&app);
                capture::restore_editor_after_capture(&app, &orch_for_ui);
            }
            Ok(session)
        }
        Err(e) => {
            capture::show_active_overlays(&app, active_overlay_count);
            Err(e)
        }
    }
}

/// Abort the in-progress capture and hide all overlays.
#[tauri::command]
fn cmd_cancel_capture(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    source_path: Option<String>,
) -> Result<(), String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    if let Some(source_path) = source_path.as_deref() {
        orchestrator.require_capture_path(source_path)?;
    }
    orchestrator.cancel();
    capture::hide_all_overlays(&app);
    resign_overlay_activation(&app);
    capture::restore_editor_after_capture(&app, orchestrator.inner());
    Ok(())
}

/// After overlay hide, drop Accessory key-window status and reactivate the
/// previous app. Double-tap Option is a global NSEvent monitor and would
/// otherwise stay deaf until the user clicked another app.
fn resign_overlay_activation(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        let app = app.clone();
        let _ = app.run_on_main_thread(move || {
            crate::platform::mac_adapter::restore_previous_app();
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
}

/// The app config, loaded from the app config dir; missing/corrupt -> defaults.
fn app_config(app: &tauri::AppHandle) -> AppConfig {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join("config.json"))
        .map(|path| config::load(&path))
        .unwrap_or_default()
}

/// Read the app config (missing/corrupt -> defaults).
#[tauri::command]
fn cmd_get_config(app: tauri::AppHandle) -> Result<AppConfig, String> {
    Ok(app_config(&app))
}

/// Reopen only registered captures and files owned by live app surfaces.
/// A save directory can contain arbitrary unrelated images.
fn validate_capture_file(
    app: &tauri::AppHandle,
    requested: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let registered = app.state::<Arc<Mutex<CaptureHistory>>>().lock()
        .unwrap_or_else(|e| e.into_inner()).validated_capture_path(requested);
    if let Some(path) = registered {
        return crate::domain::path_guard::ensure_allowed(requested, &[path]);
    }
    let orch = app.state::<Arc<CaptureOrchestrator>>();
    if !(orch.preview_matches(requested)
        || orch.committed_path(None).is_ok_and(|p| p == requested)
        || pins::owns_pin(app, requested)) {
        return Err("This image is no longer available".into());
    }
    let path = crate::domain::path_guard::ensure_allowed(requested, &[])?;
    if !path.is_file() { return Err("The image is unavailable".into()); }
    Ok(path)
}

fn app_config_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("config.json"))
}

fn app_history_path(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    Ok(app_config_path(app)?.with_file_name("history.json"))
}

fn persist_app_config(app: &tauri::AppHandle, cfg: &AppConfig) -> Result<(), String> {
    let path = app_config_path(app)?;
    persist_config(app, &path, cfg)
}

fn set_hotkey_warning(app: &tauri::AppHandle, message: String) {
    let state = app.state::<Arc<Mutex<HotkeyNotices>>>();
    let mut notices = state
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    notices.warning = Some(message.clone());
    let _ = app.emit("hotkey-warning", &message);
}

/// Persist `cfg`. If the capture hotkey preset changed, re-register first and
/// write config only on success so disk and live shortcuts cannot disagree.
/// When Windows cannot claim PrintScreen, the hotkey layer returns a working
/// fallback and this function persists the active preset instead.
fn save_config(app: &tauri::AppHandle, cfg: &AppConfig) -> Result<AppConfig, String> {
    let path = app_config_path(app)?;
    let old = config::load(&path);

    if matches!(
        hotkey::save_outcome(&old.hotkey, &cfg.hotkey, false),
        hotkey::SaveOutcome::PersistOnly
    ) {
        persist_config(app, &path, cfg)?;
        return Ok(cfg.clone());
    }

    // Decide the monitor transition up front; apply it only if the
    // re-register below succeeds (a failed re-register must not mutate
    // monitors).
    #[cfg(target_os = "macos")]
    let action = hotkey::desired_monitors(&old.hotkey, &cfg.hotkey);

    // tauri-plugin-global-shortcut has no "try register without disturbing
    // existing" primitive, and some presets share the `printscreen` binding,
    // so register-before-unregister can hit "already registered". Unlike
    // apply_monitor_action (install the new monitor, then retire the old),
    // the safe shape here is unregister → register → on failure, re-register
    // the previous preset.
    app.global_shortcut()
        .unregister_all()
        .map_err(|e| format!("failed to unregister hotkeys: {e}"))?;
    let restore_shortcut = |cause: &str| {
        let restored = app
            .global_shortcut()
            .unregister_all()
            .map_err(|error| error.to_string())
            .and_then(|_| hotkey::register(app, &old.hotkey));
        match restored {
            Ok(_) => format!("{cause}; restored previous shortcut"),
            Err(error) => format!("{cause}; failed to restore previous shortcut: {error}"),
        }
    };
    let registration = hotkey::register(app, &cfg.hotkey);
    match hotkey::save_outcome(&old.hotkey, &cfg.hotkey, registration.is_ok()) {
        hotkey::SaveOutcome::PersistOnly => {
            persist_config(app, &path, cfg)?;
            Ok(cfg.clone())
        }
        hotkey::SaveOutcome::Commit => {
            let registration = registration.expect("successful registration must have a result");
            let mut active_cfg = cfg.clone();
            active_cfg.hotkey = registration.active;
            persist_config(app, &path, &active_cfg)
                .map_err(|error| restore_shortcut(&format!("failed to save settings: {error}")))?;
            #[cfg(target_os = "macos")]
            {
                let registry = app.state::<Arc<Mutex<platform::mac_adapter::MonitorRegistry>>>();
                platform::mac_adapter::apply_monitor_action(app, &registry, action);
            }
            if let Some(message) = hotkey::registration_warning(registration) {
                set_hotkey_warning(app, message);
            }
            Ok(active_cfg)
        }
        hotkey::SaveOutcome::Rollback => {
            let e = registration
                .err()
                .unwrap_or_else(|| "unknown error".into());
            Err(restore_shortcut(&format!("hotkey re-register failed: {e}")))
        }
    }
}

fn persist_config(
    app: &tauri::AppHandle,
    path: &std::path::Path,
    cfg: &AppConfig,
) -> Result<(), String> {
    config::save(path, cfg).map_err(|e| e.to_string())?;
    apply_lang(app, cfg.lang);
    Ok(())
}

/// Push the active language to the tray, editor title, and every webview.
fn apply_lang(app: &tauri::AppHandle, lang: Lang) {
    if let Err(e) = tray::apply_lang(app, lang) {
        eprintln!("[eisen] tray lang update failed: {e}");
    }
    if let Some(window) = app.get_webview_window("editor") {
        let _ = window.set_title(lang.editor_title());
    }
    let payload = match lang {
        Lang::Vi => "Vi",
        Lang::En => "En",
    };
    let _ = app.emit("lang", payload);
}

/// Persist a full app config from the Settings view.
#[tauri::command]
fn cmd_set_config(app: tauri::AppHandle, cfg: AppConfig) -> Result<AppConfig, String> {
    let mut cfg = cfg;
    if cfg.save_dir != app_config(&app).save_dir {
        cfg.save_dir = crate::domain::path_guard::ensure_valid_target_dir(&cfg.save_dir)?;
    }
    save_config(&app, &cfg)
}

/// Restore the default config, re-register the default hotkey, return it.
#[tauri::command]
fn cmd_reset_config(app: tauri::AppHandle) -> Result<AppConfig, String> {
    let cfg = AppConfig::default();
    save_config(&app, &cfg)
}

/// The current capture session (image path, region, scale) for the editor.
#[tauri::command]
fn cmd_get_last_capture(
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<CaptureSession, String> {
    let (path, rect, scale) = orchestrator
        .last()
        .ok_or_else(|| "no capture session; commit a region first".to_string())?;
    Ok(CaptureSession { path, rect, scale })
}

/// The editor's private copy of the capture it is showing.
#[tauri::command]
fn cmd_get_editor_session(
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<CaptureSession, String> {
    let (path, rect, scale) = orchestrator
        .editor_pin()
        .ok_or_else(|| "no editor capture is open".to_string())?;
    Ok(CaptureSession { path, rect, scale })
}

/// Point the open editor at the current capture. Copies the file onto the pin
/// so a later grab cannot delete it.
#[tauri::command]
fn cmd_adopt_editor_session(
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<CaptureSession, String> {
    orchestrator.pin_from_last()?;
    let (path, rect, scale) = orchestrator
        .editor_pin()
        .ok_or_else(|| "no editor capture is open".to_string())?;
    Ok(CaptureSession { path, rect, scale })
}

fn editor_pin_path(orchestrator: &CaptureOrchestrator) -> Result<std::path::PathBuf, String> {
    orchestrator
        .editor_pin()
        .map(|(path, _, _)| path)
        .ok_or_else(|| "no editor capture is open".to_string())
}

/// Copy the pinned editor image, not the live capture session.
#[tauri::command]
async fn cmd_copy_editor(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<(), String> {
    let path = editor_pin_path(orchestrator.inner())?;
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let app_for_copy = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        keep_preview(&app_for_copy, &bytes, preview_source);
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        library::record_copy(&app_for_copy, &bytes, source_app.as_deref());
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("copy task failed: {e}"))??;
    sound::play(SoundEffect::Copy, app_config(&app).play_sounds);
    Ok(())
}

/// Save the pinned editor image, not the live capture session.
#[tauri::command]
async fn cmd_save_editor(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<SaveResult, String> {
    let path = editor_pin_path(orchestrator.inner())?;
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_preview = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        keep_preview(&app_for_preview, &bytes, preview_source);
        output::save_image(&dir, &naming::filename(&config.filename_template), &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("save task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    Ok(SaveResult { path: saved })
}

/// Copy and save the pinned editor image.
#[tauri::command]
async fn cmd_copy_and_save_editor(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<SaveResult, String> {
    let path = editor_pin_path(orchestrator.inner())?;
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_copy = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        keep_preview(&app_for_copy, &bytes, preview_source);
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        output::save_image(&dir, &naming::filename(&config.filename_template), &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("copy-and-save task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    Ok(SaveResult { path: saved })
}

/// Compute editor window geometry (width, height, x, y) centered within `monitor_frame`
/// and clamped to minimum dimensions (680x480) and monitor dimensions.
pub(crate) fn compute_editor_geometry(
    capture_rect: (f64, f64),
    monitor_frame: (f64, f64, f64, f64),
) -> (f64, f64, f64, f64) {
    const EXTRA_HEIGHT: f64 = 224.0;
    const EXTRA_WIDTH: f64 = 96.0;
    let (mon_x, mon_y, mon_w, mon_h) = monitor_frame;
    let target_w = (capture_rect.0 + EXTRA_WIDTH).max(680.0).min(mon_w);
    let target_h = (capture_rect.1 + EXTRA_HEIGHT).max(540.0).min(mon_h);
    let target_x = mon_x + (mon_w - target_w) / 2.0;
    let target_y = mon_y + (mon_h - target_h) / 2.0;
    (target_w, target_h, target_x, target_y)
}

/// Compute the editor rectangle in physical pixels for a Windows monitor.
///
/// The editor sizing policy is expressed in logical pixels, while Windows
/// monitor frames and the physical window setters use physical pixels. The
/// conversion uses the destination monitor's scale so mixed-DPI monitors and
/// negative desktop origins retain the same physical rectangle.
#[cfg(any(target_os = "windows", test))]
fn compute_editor_physical_geometry(
    capture_rect: (f64, f64),
    monitor_frame: (i32, i32, u32, u32),
    scale: f64,
) -> (i32, i32, u32, u32) {
    let (mon_x, mon_y, mon_w, mon_h) = monitor_frame;
    let logical_frame = (
        mon_x as f64 / scale,
        mon_y as f64 / scale,
        mon_w as f64 / scale,
        mon_h as f64 / scale,
    );
    let (target_w, target_h, target_x, target_y) =
        compute_editor_geometry(capture_rect, logical_frame);
    (
        (target_x * scale).round() as i32,
        (target_y * scale).round() as i32,
        (target_w * scale).round() as u32,
        (target_h * scale).round() as u32,
    )
}

const WINDOWS_SURFACE_RGB: (u8, u8, u8) = (15, 16, 21);

/// Normal decorated windows (`main`, `editor`) use transparency for macOS
/// vibrancy, while Windows uses an opaque dark surface (`#0f1015`) so WebView2
/// does not trigger `DwmEnableBlurBehindWindow` + `softbuffer` desyncs.
fn decorated_window_uses_transparency(is_windows: bool) -> bool {
    !is_windows
}

fn configure_surface_window<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    let builder = builder.transparent(decorated_window_uses_transparency(cfg!(target_os = "windows")));
    #[cfg(target_os = "windows")]
    {
        let (r, g, b) = WINDOWS_SURFACE_RGB;
        builder
            .background_color(tauri::window::Color(r, g, b, 255))
            .theme(Some(tauri::Theme::Dark))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = WINDOWS_SURFACE_RGB;
        builder
    }
}

/// Create the hub window (`main`) with uniform per-platform surface and glass.
pub(crate) fn build_main_window<M: tauri::Manager<tauri::Wry>>(
    manager: &M,
    visible: bool,
) -> tauri::Result<tauri::WebviewWindow> {
    let window = configure_surface_window(
        WebviewWindowBuilder::new(manager, "main", WebviewUrl::App("/".into()))
            .title("EiSen")
            .inner_size(990.0, 710.0)
            .min_inner_size(680.0, 480.0)
            .visible(visible)
            .skip_taskbar(true),
    )
    .build()?;
    let _ = apply_window_glass(&window);
    Ok(window)
}

/// One system glass layer behind the hub and the editor on macOS.
/// On Windows, decorated windows stay opaque `#0f1015` with a dark titlebar
/// instead of combining `MicaDark` with `transparent(true)`.
pub(crate) fn apply_window_glass(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use tauri::window::{Effect, EffectsBuilder};
        window.set_effects(
            EffectsBuilder::new()
                .effects([
                    Effect::LiquidGlassRegular,
                    Effect::UnderWindowBackground,
                ])
                .radius(16.0)
                .build(),
        )?;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = window.set_theme(Some(tauri::Theme::Dark));
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = window;
    Ok(())
}

/// The monitor where the last capture finished (drag-end / largest overlap).
fn captured_monitor(app: &tauri::AppHandle) -> tauri::Result<Option<tauri::Monitor>> {
    let monitors = app.available_monitors()?;
    let target = app.state::<Arc<CaptureOrchestrator>>().target_display();
    if let Some(target) = target {
        let geometries = monitors
            .iter()
            .map(crate::core::capture::display_geometry_from_tauri)
            .collect::<Vec<_>>();
        if let Some(idx) = geometries.iter().position(|monitor| {
            monitor.x == target.x
                && monitor.y == target.y
                && monitor.width == target.width
                && monitor.height == target.height
        }) {
            return Ok(monitors.get(idx).cloned());
        }
        if let Some(idx) = geometries.iter().position(|monitor| {
            monitor.width == target.width
                && monitor.height == target.height
                && (monitor.scale - target.scale).abs() < 1e-3
        }) {
            return Ok(monitors.get(idx).cloned());
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(active_idx) = crate::platform::mac_adapter::active_display_index() {
        return Ok(monitors.get(active_idx).cloned());
    }
    Ok(None)
}

/// Create (once) and reveal the editor window, sized to the current capture
/// region plus the toolbar, centered on the screen.
///
/// The first open copies the capture to the editor pin. A later open leaves
/// that pin alone and asks the editor to adopt the new capture only when it
/// has no marks.
fn show_editor(app: &tauri::AppHandle, orchestrator: &CaptureOrchestrator) -> tauri::Result<()> {
    let replacing = app.get_webview_window("editor").is_some();
    if !replacing {
        orchestrator
            .pin_from_last()
            .map_err(std::io::Error::other)?;
    }
    let window = if let Some(w) = app.get_webview_window("editor") {
        w
    } else {
        configure_surface_window(
            WebviewWindowBuilder::new(app, "editor", WebviewUrl::App("editor".into()))
                .title(app_config(app).lang.editor_title())
                .always_on_top(true)
                .skip_taskbar(true)
                .visible(false)
                .focused(false)
                .min_inner_size(680.0, 480.0),
        )
        .build()?
    };
    let _ = window.set_title(app_config(app).lang.editor_title());
    let _ = apply_window_glass(&window);
    if let Some((_, rect, _)) = orchestrator.last().filter(|_| !replacing) {
        let monitor = captured_monitor(app).ok().flatten()
            .or_else(|| app.get_webview_window("main")?.current_monitor().ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten());
        if let Some(mon) = monitor {
            let scale = mon.scale_factor();
            let size = mon.size();
            let pos = mon.position();

            #[cfg(target_os = "windows")]
            {
                let (target_x, target_y, target_w, target_h) = compute_editor_physical_geometry(
                    (rect.width, rect.height),
                    (pos.x, pos.y, size.width, size.height),
                    scale,
                );
                let _ = window.set_min_size(Some(tauri::LogicalSize::new(680.0, 480.0)));
                let _ = window.set_position(tauri::PhysicalPosition::new(target_x, target_y));
                let _ = window.set_size(tauri::PhysicalSize::new(target_w, target_h));
            }
            #[cfg(not(target_os = "windows"))]
            {
                let mon_w = size.width as f64 / scale;
                let mon_h = size.height as f64 / scale;
                let mon_x = pos.x as f64 / scale;
                let mon_y = pos.y as f64 / scale;

                let (target_w, target_h, target_x, target_y) = compute_editor_geometry(
                    (rect.width, rect.height),
                    (mon_x, mon_y, mon_w, mon_h),
                );

                let _ = window.set_min_size(Some(tauri::LogicalSize::new(680.0, 480.0)));
                let _ = window.set_position(tauri::LogicalPosition::new(target_x, target_y));
                let _ = window.set_size(tauri::LogicalSize::new(target_w, target_h));
            }
        } else {
            const EXTRA_HEIGHT: f64 = 224.0;
            const EXTRA_WIDTH: f64 = 96.0;
            let target_w = (rect.width + EXTRA_WIDTH).max(680.0);
            let target_h = (rect.height + EXTRA_HEIGHT).max(540.0);
            let _ = window.set_min_size(Some(tauri::LogicalSize::new(680.0, 480.0)));
            let _ = window.set_size(tauri::LogicalSize::new(target_w, target_h));
            let _ = window.center();
        }
    }
    if replacing {
        window.show()?;
        window.set_focus()?;
        let _ = window.emit("editor-replace-request", ());
    }
    orchestrator.clear_editor_suspended();
    Ok(())
}

#[tauri::command]
fn cmd_editor_ready(
    window: tauri::WebviewWindow,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    path: Option<String>,
) -> Result<(), String> {
    if window.label() != "editor" {
        return Err("only the editor can confirm image readiness".to_string());
    }
    if let Some(path) = path {
        if editor_pin_path(orchestrator.inner())?.as_os_str() != path.as_str() {
            return Ok(());
        }
    }
    if orchestrator.is_busy() {
        orchestrator.mark_editor_suspended();
    } else if !window.is_visible().map_err(|e| e.to_string())? {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Reopen an existing capture image (from the session history) in the editor.
#[tauri::command]
async fn cmd_open_in_editor(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    path: String,
    committed: Option<bool>,
) -> Result<(), String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    if app.get_webview_window("scroll").is_some() {return Err("Finish scrolling capture first".into());}
    if committed.unwrap_or(false) {
        orchestrator.committed_path(Some(&path))?;
        capture::hide_all_overlays(&app);
        sound::play(SoundEffect::Shutter, app_config(&app).play_sounds);
        return show_editor(&app, orchestrator.inner()).map_err(|e| e.to_string());
    }
    let allowed = validate_capture_file(&app, std::path::Path::new(&path))?;
    if capture::all_overlay_windows(&app)
        .iter()
        .any(|overlay| overlay.is_visible().unwrap_or(false))
    {
        return Err(
            "a capture is in progress; finish or cancel it before reopening".to_string(),
        );
    }
    let source = app.state::<Arc<Mutex<CaptureHistory>>>().lock()
        .unwrap_or_else(|e| e.into_inner()).library_entries().find(|e|e.path == path)
        .and_then(|e|e.library.source_app.clone())
        .or_else(|| pins::pin_source(&allowed))
        .or_else(|| orchestrator.preview_source(&allowed));
    let capture = Arc::clone(orchestrator.inner());
    tauri::async_runtime::spawn_blocking(move || {
        capture.reopen(&allowed)?;
        capture.set_source(source);
        Ok::<(),String>(())
    })
        .await
        .map_err(|e| format!("reopen task failed: {e}"))??;
    show_editor(&app, &orchestrator).map_err(|e| e.to_string())
}

/// Return the path of a cached thumbnail for a capture image, generating it
/// on first request. The frontend converts the returned path via
/// convertFileSrc.
#[tauri::command]
async fn cmd_get_thumbnail(app: tauri::AppHandle, path: String) -> Result<String, String> {
    let src = validate_capture_file(&app, std::path::Path::new(&path))?;

    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("thumbnails");
    // Decode/resize can take hundreds of ms per image; keep it off the main
    // thread like the other heavy commands (plan 026). Owned values only
    // cross the spawn boundary — State is not Send.
    tauri::async_runtime::spawn_blocking(move || crate::domain::thumbnail::generate(&src, &dir))
        .await
        .map_err(|e| format!("thumbnail task failed: {e}"))?
        .map(|thumb| thumb.to_string_lossy().into_owned())
}

/// Copy the captured region PNG to the system clipboard.
#[tauri::command]
async fn cmd_copy(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    capture_path: Option<String>,
) -> Result<(), String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    let path = orchestrator.committed_path(capture_path.as_deref())?;
    // Decode + clipboard write run together in spawn_blocking. Splitting the
    // clipboard onto the main thread would require exporting decode_image from
    // output.rs (out of scope); the plugin is invoked from the blocking pool.
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(false);
    let preview_source = source_app.clone();
    let app_for_copy = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        keep_preview(&app_for_copy, &bytes, preview_source);
        library::record_copy(&app_for_copy, &bytes, source_app.as_deref());
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("copy task failed: {e}"))??;
    sound::play(SoundEffect::Copy, app_config(&app).play_sounds);
    capture::restore_editor_after_capture(&app, orchestrator.inner());
    Ok(())
}

/// Copy the PNG at `path` to the clipboard. Unlike `cmd_copy` this reads the
/// given file (a hub-gallery capture), not the orchestrator's last capture.
#[tauri::command]
async fn cmd_copy_path(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let path = validate_capture_file(&app, std::path::Path::new(&path))?;
    let app_for_copy = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read image: {e}"))?;
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("copy task failed: {e}"))??;
    sound::play(SoundEffect::Copy, app_config(&app).play_sounds);
    Ok(())
}

/// Save the captured region PNG to the configured save directory and record
/// the saved path in the session history.
#[tauri::command]
async fn cmd_save(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    capture_path: Option<String>,
) -> Result<SaveResult, String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    let path = orchestrator.committed_path(capture_path.as_deref())?;
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(false);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_preview = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        let saved = output::save_image(&dir, &naming::filename(&config.filename_template), &bytes)
            .map_err(|e| e.to_string())?;
        keep_preview(&app_for_preview, &bytes, preview_source);
        Ok::<_, String>(saved)
    })
    .await
    .map_err(|e| format!("save task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    capture::restore_editor_after_capture(&app, orchestrator.inner());
    Ok(SaveResult { path: saved })
}

/// Copy the captured region PNG to the clipboard, save it to disk and record
/// the saved path in the session history.
#[tauri::command]
async fn cmd_copy_and_save(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<SaveResult, String> {
    // State is not Send-friendly: pull the owned path out BEFORE spawning.
    let (path, _, _) = orchestrator
        .last()
        .ok_or_else(|| "no capture in progress; commit a region first".to_string())?;
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(false);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_copy = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("failed to read capture image: {e}"))?;
        keep_preview(&app_for_copy, &bytes, preview_source);
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        output::save_image(&dir, &naming::filename(&config.filename_template), &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("copy-and-save task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    Ok(SaveResult { path: saved })
}

/// Copy custom rasterized image bytes (base image + annotations) to clipboard.
#[tauri::command]
async fn cmd_copy_bytes(app: tauri::AppHandle, bytes: Vec<u8>) -> Result<(), String> {
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let app_for_copy = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        keep_preview(&app_for_copy, &bytes, preview_source);
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        library::record_copy(&app_for_copy, &bytes, source_app.as_deref());
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("copy-bytes task failed: {e}"))??;
    sound::play(SoundEffect::Copy, app_config(&app).play_sounds);
    Ok(())
}

/// Save custom rasterized image bytes (base image + annotations) to disk.
#[tauri::command]
async fn cmd_save_bytes(app: tauri::AppHandle, bytes: Vec<u8>) -> Result<SaveResult, String> {
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_preview = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        keep_preview(&app_for_preview, &bytes, preview_source);
        output::save_image(&dir, &naming::filename(&config.filename_template), &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("save-bytes task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    Ok(SaveResult { path: saved })
}

/// Copy custom rasterized image bytes to clipboard and save to disk in a single IPC call.
#[tauri::command]
async fn cmd_copy_and_save_bytes(
    app: tauri::AppHandle,
    bytes: Vec<u8>,
) -> Result<SaveResult, String> {
    let source_app = app.state::<Arc<CaptureOrchestrator>>().source_app(true);
    let preview_source = source_app.clone();
    let config = app_config(&app);
    let dir = config.save_dir;
    let app_for_copy = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        keep_preview(&app_for_copy, &bytes, preview_source);
        output::copy_image(&app_for_copy, &bytes).map_err(|e| e.to_string())?;
        output::save_image(&dir, &naming::filename(&config.filename_template), &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("copy-and-save-bytes task failed: {e}"))??;
    library::record_saved(&app, &saved, source_app.as_deref());
    sound::play(SoundEffect::Save, app_config(&app).play_sounds);
    Ok(SaveResult { path: saved })
}

/// Play a named sound effect if sounds are enabled in app configuration.
#[tauri::command]
fn cmd_play_sound(app: tauri::AppHandle, effect: String) -> Result<(), String> {
    let sound = match effect.as_str() {
        "shutter" => SoundEffect::Shutter,
        "copy" => SoundEffect::Copy,
        "save" => SoundEffect::Save,
        _ => return Err(format!("unknown sound effect: {effect}")),
    };
    sound::play(sound, app_config(&app).play_sounds);
    Ok(())
}

/// Extract text from the last capture image using native OCR.
#[tauri::command]
async fn cmd_extract_text(
    app: tauri::AppHandle,
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
    capture_path: Option<String>,
    copy_to_clipboard: Option<bool>,
) -> Result<String, String> {
    let _claim = claim_capture_action(orchestrator.inner())?;
    let path = orchestrator.committed_path(capture_path.as_deref())?;
    let text = extract_text_from_path(path).await?;
    if copy_to_clipboard.unwrap_or(false) && !text.trim().is_empty() {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        app.clipboard().write_text(text.as_str()).map_err(|e| e.to_string())?;
        sound::play(SoundEffect::Copy, app_config(&app).play_sounds);
        capture::restore_editor_after_capture(&app, orchestrator.inner());
    }
    Ok(text)
}

async fn extract_text_from_path(path: std::path::PathBuf) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || {
            platform::mac_adapter::extract_text_from_image_path(&path)
        })
        .await
        .map_err(|e| format!("OCR task failed: {e}"))?
    }
    #[cfg(target_os = "windows")]
    {
        platform::windows_adapter::extract_text_from_image_path(&path).await
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        Err("OCR is currently supported on macOS and Windows only".to_string())
    }
}

/// Extract text from the image currently pinned by the editor.
#[tauri::command]
async fn cmd_extract_editor_text(
    orchestrator: State<'_, Arc<CaptureOrchestrator>>,
) -> Result<String, String> {
    let path = editor_pin_path(orchestrator.inner())?;
    extract_text_from_path(path).await
}

/// Extract text from the editor's rendered result, so OCR reads what the user
/// would export: nothing outside a crop or under a Redact block.
#[tauri::command]
async fn cmd_extract_text_bytes(bytes: Vec<u8>) -> Result<String, String> {
    let path = capture::temp_capture_path("ocr");
    let written = path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        std::fs::write(&written, &bytes).map_err(|e| e.to_string())?;
        capture::restrict_permissions(&written);
        Ok::<_, String>(())
    })
    .await
    .map_err(|e| format!("OCR task failed: {e}"))??;
    let text = extract_text_from_path(path.clone()).await;
    let _ = std::fs::remove_file(&path);
    text
}

/// Re-publish the current history to the main window, mirroring the tray's
/// `show_history` emit behavior: entries whose file no longer exists are
/// dropped and the payload stays a `string[]` of paths (newest first).
/// Gallery removal never touches the files themselves.
fn emit_history(app: &tauri::AppHandle) {
    let state = app.state::<Arc<Mutex<CaptureHistory>>>();
    let paths = state
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .recent_paths();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.emit("history", &paths);
    }
}

/// Return the current gallery snapshot after listeners have registered. The
/// hub uses this on mount so a startup/tray event cannot be lost to webview
/// initialization timing.
#[tauri::command]
fn cmd_get_history(app: tauri::AppHandle) -> Vec<String> {
    app.state::<Arc<Mutex<CaptureHistory>>>()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .recent_paths()
}

/// Remove a path from the session history. GALLERY-ONLY: the image file on
/// disk is never deleted or moved.
#[tauri::command]
fn cmd_remove_history(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let result = app
        .state::<Arc<Mutex<CaptureHistory>>>()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove_and_persist(&path)?;
    if !result {
        return Err(format!("not in history: {path}"));
    }
    library::reconcile_library(&app);
    emit_history(&app);
    Ok(())
}

/// Last startup hotkey-registration failure, if any. The hub queries this
/// because a `setup` emit can fire before the webview has subscribed.
#[tauri::command]
fn cmd_hotkey_error(slot: State<'_, Arc<Mutex<HotkeyNotices>>>) -> Option<String> {
    slot.lock()
        .unwrap_or_else(|e| e.into_inner())
        .error
        .clone()
}

/// Last non-fatal hotkey fallback notice, if any.
#[tauri::command]
fn cmd_hotkey_warning(slot: State<'_, Arc<Mutex<HotkeyNotices>>>) -> Option<String> {
    slot.lock()
        .unwrap_or_else(|e| e.into_inner())
        .warning
        .clone()
}

/// Non-prompting Screen Recording (TCC) preflight. Never shows a system dialog.
#[tauri::command]
fn cmd_screen_permission() -> bool {
    platform::mac_adapter::has_screen_permission()
}

/// Open System Settings on Privacy & Security → Screen Recording.
#[tauri::command]
fn cmd_open_screen_settings() -> Result<(), String> {
    platform::mac_adapter::open_screen_permission_settings()
}

const FEEDBACK_WIDTH: f64 = 460.0;
const FEEDBACK_HEIGHT: f64 = 64.0;
const FEEDBACK_TOP_INSET: f64 = 44.0;

/// Top-left of the feedback window: centered on the monitor, near its top edge.
/// All arguments share one unit, logical or physical.
fn feedback_position(mon_x: f64, mon_y: f64, mon_width: f64, width: f64, inset: f64) -> (f64, f64) {
    (mon_x + (mon_width - width) / 2.0, mon_y + inset)
}

const THUMBNAIL_MAX_IMAGE: (f64, f64) = (280.0, 180.0);
const THUMBNAIL_MIN_IMAGE: (f64, f64) = (220.0, 72.0);
/// Card frame (14 px shadow inset + 6 px preview padding + 1 px image border on
/// each side) plus the 38 px message row under the framed preview.
const THUMBNAIL_CHROME: (f64, f64) = (42.0, 80.0);
/// Keep the visible card 20 px from the screen work-area edges (6 + 14 inset).
const THUMBNAIL_SCREEN_MARGIN: f64 = 6.0;

/// Window size for a thumbnail of a `width` × `height` px image.
fn thumbnail_window_size(width: f64, height: f64) -> (f64, f64) {
    let (max_w, max_h) = THUMBNAIL_MAX_IMAGE;
    let (min_w, min_h) = THUMBNAIL_MIN_IMAGE;
    let fit = (max_w / width.max(1.0)).min(max_h / height.max(1.0)).min(1.0);
    (
        (width * fit).max(min_w) + THUMBNAIL_CHROME.0,
        (height * fit).max(min_h) + THUMBNAIL_CHROME.1,
    )
}

/// Top-left of the thumbnail window: the bottom-right corner of the work area.
fn thumbnail_position(area: (f64, f64, f64, f64), size: (f64, f64), margin: f64) -> (f64, f64) {
    let (x, y, width, height) = area;
    (x + width - size.0 - margin, y + height - size.1 - margin)
}

/// The floating thumbnail is macOS-only until Windows has verification evidence.
fn thumbnail_enabled(app: &tauri::AppHandle) -> bool {
    cfg!(target_os = "macos") && app_config(app).show_thumbnail
}

/// Keep an exported image for the thumbnail. Failing only costs the preview:
/// the plain confirmation still appears.
fn keep_preview(app: &tauri::AppHandle, bytes: &[u8], source: Option<String>) {
    if !thumbnail_enabled(app) {
        return;
    }
    if let Err(e) = app.state::<Arc<CaptureOrchestrator>>().keep_preview(bytes, source) {
        eprintln!("[eisen] thumbnail preview failed: {e}");
    }
}

#[derive(Clone, serde::Serialize)]
struct FeedbackPayload {
    id: u64,
    message: String,
    kind: String,
    path: Option<String>,
    preview: Option<String>,
    duration_ms: Option<u64>,
}

static NEXT_FEEDBACK_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);
#[cfg(target_os = "macos")]
static NEXT_PREVIEW_DRAG_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1);
static ACTIVE_FEEDBACK_ID: Mutex<Option<u64>> = Mutex::new(None);

fn feedback_monitor(app: &tauri::AppHandle) -> Option<tauri::Monitor> {
    captured_monitor(app)
        .ok()
        .flatten()
        .or_else(|| app.get_webview_window("main")?.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten())
}

fn place_thumbnail_window(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    image: &std::path::Path,
) {
    let Some(mon) = feedback_monitor(app) else {
        return;
    };
    let (width, height) = capture::png_dimensions(image).unwrap_or((1, 1));
    let size = thumbnail_window_size(width as f64, height as f64);
    let scale = mon.scale_factor();
    let work = mon.work_area();
    let (x, y) = thumbnail_position(
        (
            work.position.x as f64 / scale,
            work.position.y as f64 / scale,
            work.size.width as f64 / scale,
            work.size.height as f64 / scale,
        ),
        size,
        THUMBNAIL_SCREEN_MARGIN,
    );
    let _ = window.set_size(tauri::LogicalSize::new(size.0, size.1));
    let _ = window.set_position(tauri::LogicalPosition::new(x, y));
}

fn place_feedback_window(app: &tauri::AppHandle, window: &tauri::WebviewWindow) {
    let Some(mon) = feedback_monitor(app) else {
        return;
    };
    let scale = mon.scale_factor();
    let size = mon.size();
    let pos = mon.position();
    #[cfg(target_os = "windows")]
    {
        let (x, y) = feedback_position(
            pos.x as f64,
            pos.y as f64,
            size.width as f64,
            FEEDBACK_WIDTH * scale,
            FEEDBACK_TOP_INSET * scale,
        );
        let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let (x, y) = feedback_position(
            pos.x as f64 / scale,
            pos.y as f64 / scale,
            size.width as f64 / scale,
            FEEDBACK_WIDTH,
            FEEDBACK_TOP_INSET,
        );
        let _ = window.set_position(tauri::LogicalPosition::new(x, y));
    }
}

/// Confirm a finished action after its overlay or editor window has gone away.
#[tauri::command]
fn cmd_show_feedback(
    app: tauri::AppHandle,
    message: String,
    kind: String,
    path: Option<String>,
) -> Result<(), String> {
    let orchestrator = app.state::<Arc<CaptureOrchestrator>>();
    let window = app
        .get_webview_window("feedback")
        .ok_or_else(|| "feedback window is unavailable".to_string())?;
    let preview = if kind == "ok" {
        orchestrator.preview()
    } else {
        None
    };
    if preview.is_none() {
        orchestrator.clear_preview();
    }
    let mut active_feedback = ACTIVE_FEEDBACK_ID.lock().unwrap_or_else(|e| e.into_inner());
    let feedback_id = NEXT_FEEDBACK_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *active_feedback = Some(feedback_id);
    #[cfg(target_os = "macos")]
    platform::mac_adapter::prepare_feedback_window(&window);
    match &preview {
        Some(image) => place_thumbnail_window(&app, &window, image),
        None => {
            let _ = window.set_size(tauri::LogicalSize::new(FEEDBACK_WIDTH, FEEDBACK_HEIGHT));
            place_feedback_window(&app, &window);
        }
    }
    let duration_ms = if preview.is_some() {
        let secs = app_config(&app).thumbnail_duration;
        Some((secs * 1000.0).round().max(500.0) as u64)
    } else {
        None
    };
    if let Err(err) = window.emit(
        "feedback-show",
        FeedbackPayload {
            id: feedback_id,
            message,
            kind,
            path,
            preview: preview.map(|image| image.to_string_lossy().into_owned()),
            duration_ms,
        },
    ) {
        *active_feedback = None;
        return Err(err.to_string());
    }
    #[cfg(target_os = "macos")]
    platform::mac_adapter::show_without_activation(&window);
    #[cfg(not(target_os = "macos"))]
    if let Err(err) = window.show() {
        *active_feedback = None;
        return Err(err.to_string());
    }
    Ok(())
}

#[tauri::command]
fn cmd_hide_feedback(app: tauri::AppHandle, feedback_id: u64, preview: Option<String>) {
    let mut active_feedback = ACTIVE_FEEDBACK_ID.lock().unwrap_or_else(|e| e.into_inner());
    if *active_feedback != Some(feedback_id) {
        return;
    }
    *active_feedback = None;
    if let Some(window) = app.get_webview_window("feedback") {
        #[cfg(target_os = "macos")]
        platform::mac_adapter::prepare_feedback_window(&window);
        let _ = window.hide();
    }
    if let Some(preview) = preview {
        app.state::<Arc<CaptureOrchestrator>>()
            .clear_preview_if(&preview);
    }
}

/// Start dragging the thumbnail's image out to another app.
#[tauri::command]
fn cmd_start_preview_drag(
    app: tauri::AppHandle,
    feedback_id: u64,
    preview: String,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let window = app
            .get_webview_window("feedback")
            .ok_or_else(|| "feedback window is unavailable".to_string())?;
        let lease = {
            let active_feedback = ACTIVE_FEEDBACK_ID.lock().unwrap_or_else(|e| e.into_inner());
            if *active_feedback != Some(feedback_id) {
                None
            } else {
                app.state::<Arc<CaptureOrchestrator>>()
                    .begin_preview_drag(&preview)
            }
        };
        let Some(lease) = lease else {
            let _ = window.emit("feedback-drag-ended", feedback_id);
            return Ok(());
        };
        let drag_id = NEXT_PREVIEW_DRAG_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let app_for_drag = app.clone();
        app.run_on_main_thread(move || {
            let active_feedback = ACTIVE_FEEDBACK_ID.lock().unwrap_or_else(|e| e.into_inner());
            let current_preview = app_for_drag
                .state::<Arc<CaptureOrchestrator>>()
                .preview_matches(lease.path());
            if *active_feedback != Some(feedback_id) || !current_preview {
                let _ = window.emit("feedback-drag-ended", feedback_id);
                return;
            }
            if let Err(e) = platform::mac_adapter::start_file_drag(
                &app_for_drag,
                &window,
                feedback_id,
                drag_id,
                lease,
            ) {
                eprintln!("[eisen] thumbnail drag failed: {e}");
                let _ = window.emit("feedback-drag-ended", feedback_id);
            }
        })
        .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, feedback_id, preview);
        Err("dragging a thumbnail is only supported on macOS".to_string())
    }
}

/// Show a saved capture in Finder or File Explorer.
#[tauri::command]
fn cmd_reveal_path(app: tauri::AppHandle, path: String) -> Result<(), String> {
    // A deliberately private save is absent from History. Reveal only a
    // regular PNG in the configured directory, never an arbitrary path.
    let requested = std::path::Path::new(&path);
    let path = validate_capture_file(&app, requested).or_else(|_| {
        let dir = app_config(&app).save_dir;
        if requested.parent() != Some(dir.as_path()) || !requested.extension().is_some_and(|s|s=="png")
            || !requested.symlink_metadata().is_ok_and(|m|m.is_file()) {
            return Err("Unavailable file".to_string());
        }
        crate::domain::path_guard::ensure_allowed(requested, &[dir])
    })?;
    #[cfg(target_os = "macos")]
    return platform::mac_adapter::reveal_in_file_manager(&path);
    #[cfg(target_os = "windows")]
    return platform::windows_adapter::reveal_in_file_manager(&path);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Err("reveal is supported on macOS and Windows only".to_string())
}

/// Return the application semantic version (from Cargo.toml at compile time).
#[tauri::command]
fn cmd_get_app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Snapshot the in-app updater support flag and current update status.
#[tauri::command]
fn cmd_updater_status(
    updater: State<'_, Arc<core::updater::UpdaterManager>>,
) -> core::updater::UpdaterStatus {
    updater.snapshot()
}

/// Check GitHub Releases for a newer signed EiSen release.
#[tauri::command]
async fn cmd_check_for_update(
    app: tauri::AppHandle,
    updater: State<'_, Arc<core::updater::UpdaterManager>>,
) -> Result<core::updater::UpdaterStatus, String> {
    let manager = updater.inner().clone();
    manager.check(&app).await
}

/// Download, verify Minisign signature, install, and restart into the update.
#[tauri::command]
async fn cmd_install_update(
    app: tauri::AppHandle,
    updater: State<'_, Arc<core::updater::UpdaterManager>>,
) -> Result<(), String> {
    let manager = updater.inner().clone();
    manager.install(&app).await
}

/// Keep EiSen out of the macOS Dock and Recent Applications before `app.run()`
/// triggers `AppDelegate::did_finish_launching`. Configuring this only inside
/// `.setup()` runs after `tao` applies its `Regular` default.
#[cfg(target_os = "macos")]
fn configure_macos_background_app<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    app.set_dock_visibility(false);
}

/// Mirror Tauri's default macOS Edit/File/View/Window menu without `Quit` (`Cmd+Q`)
/// so pressing `Cmd+Q` during a capture or edit never terminates the background
/// tray app; users quit intentionally from the menu-bar icon instead.
#[cfg(target_os = "macos")]
fn build_macos_menu<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{
        AboutMetadata, Menu, PredefinedMenuItem, Submenu, HELP_SUBMENU_ID, WINDOW_SUBMENU_ID,
    };

    let pkg_info = app_handle.package_info();
    let config = app_handle.config();
    let about_metadata = AboutMetadata {
        name: Some(pkg_info.name.clone()),
        version: Some(pkg_info.version.to_string()),
        copyright: config.bundle.copyright.clone(),
        authors: config.bundle.publisher.clone().map(|p| vec![p]),
        ..Default::default()
    };

    Menu::with_items(
        app_handle,
        &[
            &Submenu::with_items(
                app_handle,
                pkg_info.name.clone(),
                true,
                &[
                    &PredefinedMenuItem::about(app_handle, None, Some(about_metadata))?,
                    &PredefinedMenuItem::separator(app_handle)?,
                    &PredefinedMenuItem::services(app_handle, None)?,
                    &PredefinedMenuItem::separator(app_handle)?,
                    &PredefinedMenuItem::hide(app_handle, None)?,
                    &PredefinedMenuItem::hide_others(app_handle, None)?,
                ],
            )?,
            &Submenu::with_items(
                app_handle,
                "File",
                true,
                &[&PredefinedMenuItem::close_window(app_handle, None)?],
            )?,
            &Submenu::with_items(
                app_handle,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::undo(app_handle, None)?,
                    &PredefinedMenuItem::redo(app_handle, None)?,
                    &PredefinedMenuItem::separator(app_handle)?,
                    &PredefinedMenuItem::cut(app_handle, None)?,
                    &PredefinedMenuItem::copy(app_handle, None)?,
                    &PredefinedMenuItem::paste(app_handle, None)?,
                    &PredefinedMenuItem::select_all(app_handle, None)?,
                ],
            )?,
            &Submenu::with_items(
                app_handle,
                "View",
                true,
                &[&PredefinedMenuItem::fullscreen(app_handle, None)?],
            )?,
            &Submenu::with_id_and_items(
                app_handle,
                WINDOW_SUBMENU_ID,
                "Window",
                true,
                &[
                    &PredefinedMenuItem::minimize(app_handle, None)?,
                    &PredefinedMenuItem::maximize(app_handle, None)?,
                    &PredefinedMenuItem::separator(app_handle)?,
                    &PredefinedMenuItem::close_window(app_handle, None)?,
                ],
            )?,
            &Submenu::with_id_and_items(app_handle, HELP_SUBMENU_ID, "Help", true, &[])?,
        ],
    )
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "macos")]
    let orchestrator = Arc::new(CaptureOrchestrator::new(platform::MacAdapter));
    #[cfg(target_os = "windows")]
    let orchestrator = Arc::new(CaptureOrchestrator::new(platform::WindowsAdapter));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let orchestrator = Arc::new(CaptureOrchestrator::new(platform::MacAdapter));

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(orchestrator)
        .manage(Arc::new(Mutex::new(CaptureHistory::new(library::MAX_LIBRARY_ITEMS))))
        .manage(Arc::new(Mutex::new(HotkeyNotices::default())))
        .manage(Arc::new(core::updater::UpdaterManager::new()));

    #[cfg(feature = "updater")]
    let builder = if core::updater::is_supported() {
        builder.plugin(tauri_plugin_updater::Builder::new().build())
    } else {
        builder
    };

// NOTE: MonitorRegistry must be managed on the Builder chain (applied during
// `build()`), NOT inside `.setup()` — the setup closure runs from the
// runtime's Ready callback, and an in-setup `manage()` was observed missing
// from the state map when the same closure then called `state()` for it
// (launch panic: "state() called before manage()").
#[cfg(target_os = "macos")]
let builder = {
    let builder = builder;
    builder
        .manage(Arc::new(std::sync::Mutex::new(
            platform::mac_adapter::MonitorRegistry::new(),
        )))
        .enable_macos_default_menu(false)
        .menu(build_macos_menu)
};
#[cfg(not(target_os = "macos"))]
let builder = builder;

    let app = builder
        .setup(|app| {
            core::capture::cleanup_stale_temp_files();

            if let Err(e) = build_main_window(app, false) {
                eprintln!("[eisen] hub window failed: {e}");
            }

            let mut cfg = app_config(app.handle());
            match app_history_path(app.handle()) {
                Ok(path) => match CaptureHistory::load_or_migrate(&path, &cfg.save_dir, library::MAX_LIBRARY_ITEMS) {
                    Ok(history) => {
                        *app
                            .state::<Arc<Mutex<CaptureHistory>>>()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner()) = history;
                    }
                    Err(error) => {
                        eprintln!("[eisen] failed to load capture history: {error}");
                        *app
                            .state::<Arc<Mutex<CaptureHistory>>>()
                            .lock()
                            .unwrap_or_else(|e| e.into_inner()) =
                            CaptureHistory::new(library::MAX_LIBRARY_ITEMS);
                    }
                },
                Err(error) => eprintln!("[eisen] failed to locate capture history: {error}"),
            }
            library::reconcile_library(app.handle());
            library::schedule_indexing(app.handle());
            let startup_monitors = app.available_monitors().unwrap_or_default();
            let overlay_count = startup_monitors.len().max(1);
            for idx in 0..overlay_count {
                let label = core::capture::overlay_label(idx);
                let overlay = core::capture::build_overlay_window(app, &label)?;
                if let Some(monitor) = startup_monitors.get(idx) {
                    let size = monitor.size();
                    let pos = monitor.position();
                    #[cfg(target_os = "windows")]
                    {
                        let _ = overlay.set_position(tauri::PhysicalPosition::new(pos.x, pos.y));
                        let _ = overlay.set_size(tauri::PhysicalSize::new(size.width, size.height));
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let scale = monitor.scale_factor();
                        let _ = overlay.set_position(tauri::LogicalPosition::new(
                            pos.x as f64 / scale,
                            pos.y as f64 / scale,
                        ));
                        let _ = overlay.set_size(tauri::LogicalSize::new(
                            size.width as f64 / scale,
                            size.height as f64 / scale,
                        ));
                    }
                }
            }
            // Created up front so the first confirmation appears without a load delay.
            match WebviewWindowBuilder::new(app, "feedback", WebviewUrl::App("feedback".into()))
                .title("EiSen")
                .decorations(false)
                .transparent(true)
                .always_on_top(true)
                .skip_taskbar(true)
                .shadow(false)
                .resizable(false)
                .focused(false)
                .focusable(false)
                .accept_first_mouse(true)
                .visible(false)
                .inner_size(FEEDBACK_WIDTH, FEEDBACK_HEIGHT)
                .build()
            {
                Ok(_feedback) => {
                    #[cfg(target_os = "macos")]
                    platform::mac_adapter::elevate_feedback_window(&_feedback);
                }
                Err(e) => eprintln!("[eisen] feedback window failed: {e}"),
            }
            if let Err(e) = tray::setup(app.handle(), cfg.lang) {
                eprintln!("[eisen] tray setup failed: {e}");
            }
            match hotkey::register(app.handle(), &cfg.hotkey) {
                Ok(registration) => {
                    if registration.active != cfg.hotkey {
                        cfg.hotkey = registration.active;
                        if let Err(e) = persist_app_config(app.handle(), &cfg) {
                            eprintln!("[eisen] failed to persist hotkey fallback: {e}");
                        }
                    }
                    if let Some(message) = hotkey::registration_warning(registration) {
                        set_hotkey_warning(app.handle(), message);
                    }
                    #[cfg(target_os = "macos")]
                    {
                        use crate::core::hotkey::MonitorAction;
                        let registry =
                            app.state::<Arc<Mutex<platform::mac_adapter::MonitorRegistry>>>();
                        let action = match hotkey::preset_monitor_kind(&cfg.hotkey) {
                            Some(kind) => MonitorAction::Add(kind),
                            None => MonitorAction::RemoveAll,
                        };
                        platform::mac_adapter::apply_monitor_action(app.handle(), &registry, action);
                    }
                }
                Err(e) => {
                    eprintln!("[eisen] hotkey registration failed: {e}");
                    let message = e.to_string();
                    let state = app.state::<Arc<Mutex<HotkeyNotices>>>();
                    let mut notices = state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    notices.error = Some(message.clone());
                    let _ = app.emit("hotkey-error", &message);
                }
            }
            core::updater::spawn_startup_check(app.handle().clone(), cfg.auto_check_updates);
            Ok(())
        })
        .on_window_event(|window, event| {
            match event {
                tauri::WindowEvent::Destroyed if window.label().starts_with("pin-") => pins::cleanup_pin(window.label()),
                tauri::WindowEvent::Destroyed if window.label() == "scroll" => scroll::closed(window.app_handle()),
                tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. })
                    if matches!(window.label(), "main" | "editor") => {
                    if let Some(path) = paths.first() {
                        tools::dropped(window.app_handle().clone(), path.clone());
                    }
                }
                tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                    let _ = window.hide();
                    api.prevent_close();
                }
                // Not CloseRequested: the editor can veto a close to protect unsaved marks.
                tauri::WindowEvent::Destroyed if window.label() == "editor" => {
                    window
                        .state::<Arc<CaptureOrchestrator>>()
                        .clear_editor_pin();
                    // An open hub keeps the focus inside EiSen.
                    let hub_visible = window
                        .app_handle()
                        .get_webview_window("main")
                        .is_some_and(|main| main.is_visible().unwrap_or(false));
                    if !hub_visible {
                        resign_overlay_activation(window.app_handle());
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            library::cmd_library_list,
            library::cmd_library_update_settings,
            library::cmd_library_update_item,
            library::cmd_library_update_collection,
            library::cmd_library_trash,
            library::cmd_library_thumbnail,
            library::cmd_library_preview,
            pins::cmd_pin_image,
            pins::cmd_pin_file,
            pins::cmd_pin_edit,
            pins::cmd_pin_close,
            pins::cmd_pin_resize,
            pins::cmd_pin_opacity,
            pins::cmd_pin_click_through,
            pins::cmd_pin_recover,
            pins::cmd_pin_drag,
            tools::cmd_import_image,
            tools::cmd_apply_annotations,
            tools::cmd_capture_after,
            tools::cmd_window_list,
            tools::cmd_capture_window,
            scroll::cmd_start_scroll,
            scroll::cmd_scroll_step,
            scroll::cmd_scroll_finish,
            cmd_begin_capture,
            cmd_overlay_mounted,
            cmd_commit_region,
            cmd_cancel_capture,
            cmd_copy,
            cmd_copy_path,
            cmd_save,
            cmd_copy_and_save,
            cmd_copy_bytes,
            cmd_save_bytes,
            cmd_copy_and_save_bytes,
            cmd_get_config,
            cmd_get_history,
            cmd_set_config,
            cmd_reset_config,
            cmd_get_last_capture,
            cmd_get_editor_session,
            cmd_adopt_editor_session,
            cmd_editor_ready,
            cmd_copy_editor,
            cmd_save_editor,
            cmd_copy_and_save_editor,
            cmd_open_in_editor,
            cmd_get_thumbnail,
            cmd_extract_text,
            cmd_extract_editor_text,
            cmd_extract_text_bytes,
            recognition::cmd_recognize,
            recognition::cmd_write_text,
            cmd_remove_history,
            cmd_hotkey_error,
            cmd_hotkey_warning,
            cmd_screen_permission,
            cmd_open_screen_settings,
            cmd_get_app_version,
            cmd_updater_status,
            cmd_check_for_update,
            cmd_install_update,
            cmd_play_sound,
            cmd_show_feedback,
            cmd_hide_feedback,
            cmd_start_preview_drag,
            cmd_reveal_path
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        configure_macos_background_app(&mut app);
        app
    };

    app.run(|_, _| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_window_fits_the_image_without_upscaling() {
        // A wide image is limited by the maximum width.
        assert_eq!(thumbnail_window_size(2800.0, 1000.0), (322.0, 180.0));
        // A tall image is limited by the maximum height, and the row keeps its width.
        assert_eq!(thumbnail_window_size(500.0, 1800.0), (262.0, 260.0));
        // A small image keeps its size, within the minimum card.
        assert_eq!(thumbnail_window_size(240.0, 100.0), (282.0, 180.0));
        assert_eq!(thumbnail_window_size(20.0, 10.0), (262.0, 152.0));
    }

    #[test]
    fn decorated_windows_disable_transparency_on_windows_only() {
        assert!(decorated_window_uses_transparency(false));
        assert!(!decorated_window_uses_transparency(true));
        assert_eq!(WINDOWS_SURFACE_RGB, (15, 16, 21));
    }

    #[test]
    fn thumbnail_sits_in_the_bottom_right_of_the_work_area() {
        assert_eq!(
            thumbnail_position((1440.0, 25.0, 1920.0, 1055.0), (292.0, 156.0), 14.0),
            (3054.0, 910.0)
        );
    }

    #[test]
    fn feedback_window_centers_on_its_monitor_near_the_top() {
        assert_eq!(
            feedback_position(1440.0, -100.0, 1920.0, 460.0, 44.0),
            (2170.0, -56.0)
        );
    }

    /// Writable scratch dir OUTSIDE the implicit temp root (under the cargo
    /// target dir), so negative cases genuinely fail the allowlist — same
    /// technique as domain/path_guard.rs tests.
    fn outside_scratch(tag: &str) -> std::path::PathBuf {
        let exe = std::env::current_exe().expect("current_exe for scratch dir");
        let build_root = exe
            .ancestors()
            .nth(3)
            .expect("build root above the test executable");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = build_root.join(format!("eisen-validator-roots-scratch/{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    /// THE path-command GATE: a renderer-supplied path only reaches disk
    /// after passing ensure_allowed against an exact history entry
    /// Saved captures stay readable while arbitrary
    /// paths outside every root are rejected with `path not allowed`.
    #[test]
    fn path_allowlist_accepts_saved_and_rejects_outside_paths() {
        let scratch = outside_scratch("path-allowlist");
        let save_dir = scratch.join("shots");
        std::fs::create_dir_all(&save_dir).expect("mkdir shots");
        let saved = save_dir.join("EiSen_20260826_120000.png");
        std::fs::write(&saved, b"png").expect("write saved capture");

        let roots = vec![saved.clone()];

        let got = crate::domain::path_guard::ensure_allowed(
            std::path::Path::new(saved.to_str().expect("utf8 path")),
            &roots,
        )
        .expect("a saved capture under save_dir must stay allowed");
        assert_eq!(got, std::fs::canonicalize(&saved).expect("canonicalize"));

        let secret = save_dir.join("secret.png");
        std::fs::write(&secret, b"png").expect("write outside file");
        let err = crate::domain::path_guard::ensure_allowed(
            std::path::Path::new(secret.to_str().expect("utf8 path")),
            &roots,
        )
        .expect_err("arbitrary renderer paths outside every root must be rejected");
        assert!(
            err.starts_with("path not allowed"),
            "standard error prefix expected, got: {err}"
        );

        let _ = std::fs::remove_dir_all(&scratch);
    }

    #[test]
    fn compute_editor_geometry_centers_on_primary() {
        let capture = (400.0, 200.0);
        let monitor = (0.0, 0.0, 1920.0, 1080.0);
        let (w, h, x, y) = compute_editor_geometry(capture, monitor);
        assert_eq!(w, 680.0); // min width
        assert_eq!(h, 540.0); // min height
        assert_eq!(x, (1920.0 - 680.0) / 2.0);
        assert_eq!(y, (1080.0 - 540.0) / 2.0);
    }

    #[test]
    fn compute_editor_geometry_centers_on_secondary_display() {
        let capture = (800.0, 600.0);
        let monitor = (1920.0, 0.0, 2560.0, 1440.0);
        let (w, h, x, y) = compute_editor_geometry(capture, monitor);
        assert_eq!(w, 896.0); // 800 + 96
        assert_eq!(h, 824.0); // 600 + 224
        assert_eq!(x, 1920.0 + (2560.0 - 896.0) / 2.0);
        assert_eq!(y, (1440.0 - 824.0) / 2.0);
    }

    #[test]
    fn compute_editor_geometry_clamps_to_small_monitor() {
        let capture = (2000.0, 2000.0);
        let monitor = (0.0, 0.0, 1280.0, 800.0);
        let (w, h, x, y) = compute_editor_geometry(capture, monitor);
        assert_eq!(w, 1280.0);
        assert_eq!(h, 800.0);
        assert_eq!(x, 0.0);
        assert_eq!(y, 0.0);
    }

    #[test]
    fn compute_editor_physical_geometry_handles_mixed_dpi_and_origins() {
        let cases = [
            (
                (0, 0, 1920, 1080),
                1.0,
                (400.0, 200.0),
                (620, 270, 680, 540),
            ),
            (
                (1920, 0, 2560, 1440),
                1.25,
                (800.0, 600.0),
                (2640, 205, 1120, 1030),
            ),
            (
                (-1920, -1080, 1920, 1080),
                1.5,
                (400.0, 200.0),
                (-1470, -945, 1020, 810),
            ),
        ];

        for (monitor, scale, capture, expected) in cases {
            let actual = compute_editor_physical_geometry(capture, monitor, scale);
            assert_eq!(actual, expected);

            let (monitor_x, monitor_y, monitor_w, monitor_h) = monitor;
            let (x, y, width, height) = actual;
            assert!(x >= monitor_x);
            assert!(y >= monitor_y);
            assert!(i64::from(x) + i64::from(width) <= i64::from(monitor_x) + i64::from(monitor_w));
            assert!(
                i64::from(y) + i64::from(height) <= i64::from(monitor_y) + i64::from(monitor_h)
            );
        }
    }

    #[test]
    fn test_cmd_get_app_version_matches_cargo() {
        assert_eq!(cmd_get_app_version(), env!("CARGO_PKG_VERSION"));
    }
}
