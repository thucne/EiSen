use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
static SOURCES: LazyLock<Mutex<HashMap<PathBuf, Option<String>>>> = LazyLock::new(Mutex::default);

pub fn owns_pin(app: &AppHandle, path: &Path) -> bool {
    app.webview_windows()
        .keys()
        .any(|label| pin_path(label).as_deref() == Some(path))
}

pub fn pin_source(path: &Path) -> Option<String> {
    SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
        .cloned()
        .flatten()
}

use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

static NEXT_PIN: AtomicU64 = AtomicU64::new(1);
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_PIXELS: u64 = 100_000_000;

fn pin_path(label: &str) -> Option<PathBuf> {
    let rest = label.strip_prefix("pin-")?;
    let (pid, sequence) = rest.split_once('-')?;
    if pid.parse::<u32>().ok()? != std::process::id() || sequence.parse::<u64>().ok()? == 0 {
        return None;
    }
    Some(crate::domain::path_guard::session_temp_dir().join(format!("eisen-{label}.png")))
}

pub fn cleanup_pin(label: &str) {
    if let Some(path) = pin_path(label) {
        SOURCES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&path);
        let _ = std::fs::remove_file(path);
    }
}

fn pin_window(app: &AppHandle, label: &str) -> Result<WebviewWindow, String> {
    pin_path(label).ok_or("Invalid pin label")?;
    app.get_webview_window(label)
        .ok_or_else(|| "Pin not found".into())
}

fn image_dimensions(bytes: &[u8]) -> Result<(u32, u32), String> {
    if bytes.len() > MAX_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Pin must be a PNG under 64 MiB".into());
    }
    let reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("Pin dimensions are too large".into());
    }
    // Decode before displaying so truncated or invalid PNGs cannot create broken pins.
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok((w, h))
}

#[tauri::command]
pub async fn cmd_pin_image(
    app: AppHandle,
    bytes: Option<Vec<u8>>,
    capture_path: Option<String>,
) -> Result<String, String> {
    let orch = app.state::<std::sync::Arc<crate::CaptureOrchestrator>>();
    let source = capture_path.as_ref().and_then(|path| {
        let path = Path::new(path);
        if orch.preview_matches(path) {
            orch.preview_source(path)
        } else {
            orch.source_app(false)
        }
    });
    let validate_app = app.clone();
    let (bytes, w, h) = tauri::async_runtime::spawn_blocking(move || {
        let bytes = match (bytes, capture_path) {
            (Some(bytes), None) => bytes,
            (None, Some(path)) => {
                let path =
                    crate::validate_capture_file(&validate_app, std::path::Path::new(&path))?;
                let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
                if metadata.len() > MAX_BYTES as u64 {
                    return Err("Pin image is too large".into());
                }
                std::fs::read(path).map_err(|e| e.to_string())?
            }
            _ => return Err("Provide either PNG bytes or a capture path".into()),
        };
        let (w, h) = image_dimensions(&bytes)?;
        Ok::<_, String>((bytes, w, h))
    })
    .await
    .map_err(|e| e.to_string())??;
    let label = format!(
        "pin-{}-{}",
        std::process::id(),
        NEXT_PIN.fetch_add(1, Ordering::Relaxed)
    );
    let path = pin_path(&label).ok_or("Invalid pin label")?;
    std::fs::create_dir_all(path.parent().ok_or("Invalid pin directory")?)
        .map_err(|e| e.to_string())?;
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path).map_err(|e| e.to_string())?;
        crate::core::capture::restrict_permissions(&path);
        if let Err(e) = file.write_all(&bytes) {
            drop(file);
            cleanup_pin(&label);
            return Err(e.to_string());
        }
    }
    SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path, source);
    let scale = app
        .cursor_position()
        .ok()
        .and_then(|p| {
            app.available_monitors()
                .ok()?
                .into_iter()
                .find(|m| {
                    let pos = m.position();
                    let size = m.size();
                    p.x >= f64::from(pos.x)
                        && p.y >= f64::from(pos.y)
                        && p.x < f64::from(pos.x) + f64::from(size.width)
                        && p.y < f64::from(pos.y) + f64::from(size.height)
                })
                .map(|m| m.scale_factor())
        })
        .unwrap_or(1.0);
    let factor = (1.0 / scale).min(900.0 / f64::from(w.max(h)));
    let width = (f64::from(w) * factor).max(160.);
    let height = (f64::from(h) * factor).max(80.);
    // The route receives only the generated label and reads its private file through an asset URL.
    let url = "pin";
    let result = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App(url.into()))
        .title("EiSen Pin")
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(true)
        .shadow(false)
        .visible(false)
        .inner_size(width, height.min(900.0))
        .build();
    let window = match result {
        Ok(window) => window,
        Err(e) => {
            cleanup_pin(&label);
            return Err(e.to_string());
        }
    };
    if let Ok(cursor) = app.cursor_position() {
        let _ = window.set_position(tauri::PhysicalPosition::new(
            (cursor.x - width * scale / 2.0).round() as i32,
            (cursor.y - height.min(900.0) * scale / 2.0).round() as i32,
        ));
    }
    let _ = window.show();
    Ok(label)
}

#[tauri::command]
pub fn cmd_pin_file(window: WebviewWindow) -> Result<String, String> {
    pin_path(window.label())
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| "Invalid pin".into())
}

#[tauri::command]
pub async fn cmd_pin_edit(app: AppHandle, label: String) -> Result<(), String> {
    let _window = pin_window(&app, &label)?;
    let path = pin_path(&label)
        .ok_or("Invalid pin")?
        .to_string_lossy()
        .into_owned();
    let state = app.state::<std::sync::Arc<crate::CaptureOrchestrator>>();
    crate::cmd_open_in_editor(app.clone(), state, path, None).await
}

#[tauri::command]
pub fn cmd_pin_close(app: AppHandle, label: String) -> Result<(), String> {
    let window = pin_window(&app, &label)?;
    window.destroy().map_err(|e| e.to_string())?;
    cleanup_pin(&label);
    Ok(())
}

#[tauri::command]
pub fn cmd_pin_resize(
    app: AppHandle,
    label: String,
    width: f64,
    height: f64,
) -> Result<(), String> {
    if !width.is_finite()
        || !height.is_finite()
        || !(40.0..=8192.0).contains(&width)
        || !(40.0..=8192.0).contains(&height)
    {
        return Err("Invalid pin size".into());
    }
    pin_window(&app, &label)?
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_pin_opacity(app: AppHandle, label: String, opacity: f64) -> Result<(), String> {
    if !opacity.is_finite() {
        return Err("Invalid opacity".into());
    }
    pin_window(&app, &label)?
        .emit_to(label.as_str(), "pin-opacity", opacity.clamp(0.1, 1.0))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_pin_click_through(app: AppHandle, label: String, enabled: bool) -> Result<(), String> {
    pin_window(&app, &label)?
        .set_ignore_cursor_events(enabled)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cmd_pin_drag(app: AppHandle, label: String) -> Result<(), String> {
    pin_window(&app, &label)?
        .start_dragging()
        .map_err(|e| e.to_string())
}

pub fn recover_pins(app: &AppHandle) -> Result<(), String> {
    for (label, window) in app.webview_windows() {
        if pin_path(&label).is_some() {
            window
                .set_ignore_cursor_events(false)
                .map_err(|e| e.to_string())?;
            let _ = window.emit_to(label.as_str(), "pin-recovered", ());
            let _ = window.show();
        }
    }
    Ok(())
}

#[tauri::command]
pub fn cmd_pin_recover(app: AppHandle) -> Result<(), String> {
    recover_pins(&app)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_untrusted_labels_and_invalid_images() {
        assert!(pin_path("pin-../../file").is_none());
        assert!(pin_path("main").is_none());
        assert!(pin_path(&format!("pin-{}-1", std::process::id())).is_some());
        assert!(image_dimensions(b"not a png").is_err());
    }
}
