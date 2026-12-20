use crate::{capture, claim_capture_action, show_editor, CaptureOrchestrator, LogicalRect};
use image::{ImageFormat, RgbaImage};
use std::{io::Cursor, path::PathBuf, sync::Arc};
use tauri::{AppHandle, Manager};

const MAX_BYTES: usize = 96 * 1024 * 1024;

pub(crate) struct Temporary(pub PathBuf);
impl Temporary {
    pub fn new(kind: &str) -> Self {
        Self(capture::temp_capture_path(kind))
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() > MAX_BYTES {
        return Err("Image exceeds 96 MiB".into());
    }
    let format = image::guess_format(bytes).map_err(|_| "Choose a PNG or JPEG image")?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return Err("Choose a PNG or JPEG image".into());
    }
    let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    if w == 0 || h == 0 || w > 32768 || h > 32768 || u64::from(w) * u64::from(h) > 64_000_000 {
        return Err("Image exceeds the 64 megapixel limit".into());
    }
    image::load_from_memory_with_format(bytes, format)
        .map(|img| img.into_rgba8())
        .map_err(|e| e.to_string())
}

pub fn frontmost_app() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()?
            .localizedName()
            .map(|s| s.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        xcap::Window::all()
            .ok()?
            .into_iter()
            .find(|w| w.is_focused().unwrap_or(false))?
            .app_name()
            .ok()
    }
}

pub fn open_image(
    app: &AppHandle,
    orch: &CaptureOrchestrator,
    image: &RgbaImage,
    source: Option<String>,
) -> Result<(), String> {
    let file = Temporary::new("import");
    image.save(&file.0).map_err(|e| e.to_string())?;
    capture::restrict_permissions(&file.0);
    orch.reopen(&file.0)?;
    orch.set_source(source);
    show_editor(app, orch).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cmd_import_image(app: AppHandle, bytes: Vec<u8>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        if app.get_webview_window("scroll").is_some() {
            return Err("Finish scrolling capture first".into());
        }
        let image = decode(&bytes)?;
        open_image(&app, &orch, &image, None)
    })
    .await
    .map_err(|e| e.to_string())?
}

// Accept file paths only from the OS drag event. A webview may submit image bytes, never an arbitrary path.
pub fn dropped(app: AppHandle, path: PathBuf) {
    tauri::async_runtime::spawn(async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
                return Err("Choose a PNG or JPEG under 96 MiB".into());
            }
            std::fs::read(path).map_err(|e| e.to_string())
        })
        .await;
        let outcome = match result {
            Ok(Ok(bytes)) => cmd_import_image(app.clone(), bytes).await,
            Ok(Err(e)) => Err(e),
            Err(e) => Err(e.to_string()),
        };
        if let Err(message) = outcome {
            let _ = crate::cmd_show_feedback(app, message, "err".into(), None);
        }
    });
}

#[tauri::command]
pub async fn cmd_apply_annotations(
    app: AppHandle,
    capture_path: String,
    bytes: Vec<u8>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        let path = orch.committed_path(Some(&capture_path))?;
        let image = decode(&bytes)?;
        if Some(image.dimensions()) != capture::png_dimensions(&path) {
            return Err("Selection size changed".into());
        }
        let temp = Temporary::new("marks");
        image.save(&temp.0).map_err(|e| e.to_string())?;
        capture::restrict_permissions(&temp.0);
        std::fs::rename(&temp.0, path).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cmd_capture_after(app: AppHandle, seconds: u64) -> Result<(), String> {
    if ![3, 5, 10].contains(&seconds) {
        return Err("Invalid timer".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(main) = app.get_webview_window("main") {
            let _ = main.hide();
        }
        std::thread::sleep(std::time::Duration::from_secs(seconds));
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        if orch.is_busy() {
            return Err("Another capture is active".to_string());
        }
        capture::begin_capture(&app).map(|_| ())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Serialize)]
pub struct WindowInfo {
    id: u32,
    rect: LogicalRect,
    name: String,
}
// Capture the exclusions before the overlay takes focus. Bounds are
// conservative: even a partially occluded excluded window may match.
#[derive(Default)]
pub struct Exclusions {
    pub windows: Vec<(String, LogicalRect)>,
    pub fallback: Option<String>,
}
impl Exclusions {
    pub fn snapshot(app: &AppHandle) -> Self {
        let settings = app
            .state::<Arc<std::sync::Mutex<crate::CaptureHistory>>>()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .library_settings
            .clone();
        if settings.excluded_apps.is_empty() {
            return Self::default();
        }
        let mut result = Self::default();
        let Ok(windows) = xcap::Window::all() else {
            result.fallback = settings.excluded_apps.first().cloned();
            return result;
        };
        for w in windows {
            if w.pid().ok() == Some(std::process::id()) || w.is_minimized().unwrap_or(false) {
                continue;
            }
            let Ok(name) = w.app_name() else { continue };
            if !settings.excludes(Some(&name)) {
                continue;
            }
            match (w.x(), w.y(), w.width(), w.height()) {
                (Ok(x), Ok(y), Ok(width), Ok(height)) => result.windows.push((
                    name,
                    LogicalRect {
                        left: x.into(),
                        top: y.into(),
                        width: width.into(),
                        height: height.into(),
                    },
                )),
                _ => result.fallback = Some(name),
            }
        }
        result
    }
    pub fn blocked_source(&self, rect: LogicalRect) -> Option<String> {
        self.fallback.clone().or_else(|| {
            self.windows
                .iter()
                .find(|(_, bounds)| rect.intersect(*bounds).is_some())
                .map(|(name, _)| name.clone())
        })
    }
}

fn describe(w: &xcap::Window) -> Option<WindowInfo> {
    if w.pid().ok()? == std::process::id() || w.is_minimized().unwrap_or(false) {
        return None;
    }
    let rect = LogicalRect {
        left: w.x().ok()? as f64,
        top: w.y().ok()? as f64,
        width: w.width().ok()? as f64,
        height: w.height().ok()? as f64,
    };
    if rect.width < 60. || rect.height < 44. {
        return None;
    }
    Some(WindowInfo {
        id: w.id().ok()?,
        rect,
        name: w.app_name().ok()?,
    })
}
#[tauri::command]
pub async fn cmd_window_list(app: AppHandle) -> Result<Vec<WindowInfo>, String> {
    if !app.state::<Arc<CaptureOrchestrator>>().is_busy() {
        return Err("No capture".into());
    }
    tauri::async_runtime::spawn_blocking(|| {
        Ok(xcap::Window::all()
            .map_err(|e| e.to_string())?
            .iter()
            .filter_map(describe)
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

fn read_window(window: &xcap::Window, shadow: bool) -> Result<RgbaImage, String> {
    #[cfg(target_os = "macos")]
    {
        let path = Temporary::new("window");
        let mut cmd = std::process::Command::new("/usr/sbin/screencapture");
        cmd.arg("-x");
        if !shadow {
            cmd.arg("-o");
        }
        let result = cmd
            .arg("-l")
            .arg(window.id().map_err(|e| e.to_string())?.to_string())
            .arg(&path.0)
            .status()
            .map_err(|e| e.to_string())?;
        if !result.success() {
            return Err("Could not capture window".into());
        }
        capture::restrict_permissions(&path.0);
        decode(&std::fs::read(&path.0).map_err(|e| e.to_string())?)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = shadow;
        window.capture_image().map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn cmd_capture_window(
    app: AppHandle,
    id: u32,
    shadow: bool,
    transparent: bool,
    content_only: bool,
    trim: Option<u32>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        let live = orch.live_session().ok_or("Selection expired")?;
        let windows = xcap::Window::all().map_err(|e| e.to_string())?;
        let (window, info) = windows
            .iter()
            .find_map(|w| {
                if w.id().ok()? != id {
                    return None;
                }
                Some((w, describe(w)?))
            })
            .ok_or("Window closed")?;
        let mut image = read_window(window, shadow && !content_only)?;
        if content_only {
            let (w, h) = image.dimensions();
            let y = (trim.unwrap_or(32) as f64 * w as f64 / info.rect.width).round() as u32;
            if y >= h {
                return Err("Title bar exceeds window height".into());
            }
            image = image::imageops::crop_imm(&image, 0, y, w, h - y).to_image();
        }
        if !transparent {
            use image::Pixel;
            for target in image.pixels_mut() {
                let mut base = image::Rgba([255, 255, 255, 255]);
                base.blend(target);
                *target = base;
            }
        }
        if !orch
            .live_session()
            .is_some_and(|s| s.session_id == live.session_id)
        {
            return Err("Selection expired".into());
        }
        capture::hide_all_overlays(&app);
        orch.cancel();
        let result = open_image(&app, &orch, &image, Some(info.name));
        if result.is_err() {
            capture::restore_editor_after_capture(&app, &orch);
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusion_matches_even_when_other_app_has_focus() {
        let rect = LogicalRect {
            left: -400.,
            top: 50.,
            width: 300.,
            height: 200.,
        };
        let filter = Exclusions {
            windows: vec![("Excluded".to_owned(), rect)],
            fallback: None,
        };
        assert_eq!(
            filter
                .blocked_source(LogicalRect {
                    left: -105.,
                    ..rect
                })
                .as_deref(),
            Some("Excluded")
        );
        assert!(filter
            .blocked_source(LogicalRect { left: 0., ..rect })
            .is_none());
    }
    #[test]
    fn imports_only_valid_bounded_images() {
        assert!(decode(b"not an image").is_err());
        let mut encoded = Cursor::new(Vec::new());
        RgbaImage::new(3, 2)
            .write_to(&mut encoded, ImageFormat::Png)
            .unwrap();
        assert_eq!(decode(encoded.get_ref()).unwrap().dimensions(), (3, 2));
        assert!(decode(&encoded.get_ref()[..32]).is_err());
    }
}
