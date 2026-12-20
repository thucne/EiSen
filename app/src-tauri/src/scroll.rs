//! Manual scrolling. A fresh frame is only taken on explicit request; no
//! background polling or synthetic scrolling. Keep at most one active strip.
use crate::core::{
    capture::{CaptureOrchestrator, LastRegion, ScreenProvider},
    compositor::{self, CapturedDisplay},
};
use crate::{
    capture, claim_capture_action,
    tools::{open_image, Temporary},
};
use image::RgbaImage;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

struct Strip {
    path: String,
    region: LastRegion,
    image: RgbaImage,
    frame_height: u32,
    source: Option<String>,
}
static STRIP: Mutex<Option<Strip>> = Mutex::new(None);

fn overlap(a: &RgbaImage, b: &RgbaImage) -> Option<u32> {
    let (w, h) = b.dimensions();
    if a.width() != w || a.height() < h || w < 12 || h < 24 {
        return None;
    }
    let diff = |overlap: u32, rows: u32, cols: u32| {
        let mut error = 0u64;
        for r in 0..rows {
            let y = (2 * r + 1) * overlap / (2 * rows);
            for c in 0..cols {
                let x = (2 * c + 1) * w / (2 * cols);
                let p = a.get_pixel(x, a.height() - overlap + y);
                let q = b.get_pixel(x, y);
                for channel in 0..3 {
                    error += p[channel].abs_diff(q[channel]) as u64;
                }
            }
        }
        error as f64 / (rows * cols * 3) as f64
    };
    // Prefer the longest unambiguous overlap. Reject blank or repeating
    // sections when multiple distinct alignments are equally plausible.
    let mut best = None;
    for n in ((h / 5).max(12)..=h).rev() {
        if diff(n, 12, 24) > 6. {
            continue;
        }
        let score = diff(n, n.min(128), w.min(160));
        if score > 3. {
            continue;
        }
        if n == h && score < 0.08 {
            return Some(h);
        }
        if let Some((prev, old)) = best {
            if score >= old && score - old > 0.15 {
                continue;
            }
            if n.abs_diff(prev) > 2 && (score - old).abs() < 0.15 {
                return None;
            }
            if score >= old {
                continue;
            }
        }
        best = Some((n, score));
    }
    best.map(|(n, _)| n)
}

fn append(strip: &mut Strip, frame: &RgbaImage) -> Result<u32, String> {
    let (w, h) = frame.dimensions();
    if strip.frame_height != h {
        return Err("size".into());
    }
    let shared = overlap(&strip.image, frame).ok_or("overlap")?;
    if shared == h {
        return Err("same".into());
    }
    let existing = strip.image.height();
    let height = existing + h - shared;
    if height > 32768 || u64::from(w) * u64::from(height) > 48_000_000 {
        return Err("limit".into());
    }
    let extra = &frame.as_raw()[(shared * w * 4) as usize..];
    let mut raw = std::mem::take(&mut strip.image).into_raw();
    raw.extend_from_slice(extra);
    strip.image = RgbaImage::from_raw(w, height, raw).expect("whole RGBA rows");
    Ok(height)
}

fn grab(region: &LastRegion) -> Result<RgbaImage, String> {
    #[cfg(target_os = "windows")]
    let provider = crate::platform::WindowsAdapter;
    #[cfg(not(target_os = "windows"))]
    let provider = crate::platform::MacAdapter;
    let displays: Vec<_> = provider
        .list_displays()?
        .into_iter()
        .filter(|d| d.virtual_rect.intersect(region.rect).is_some())
        .collect();
    if displays
        .iter()
        .map(|d| d.to_display_geometry())
        .collect::<Vec<_>>()
        != region.displays
    {
        return Err("size".into());
    }
    let files: Vec<_> = displays.iter().map(|_| Temporary::new("frame")).collect();
    let paths: Vec<_> = files.iter().map(|f| f.0.clone()).collect();
    provider.capture_displays(&displays, &paths)?;
    let captures: Vec<_> = displays
        .into_iter()
        .zip(paths)
        .map(|(descriptor, image_path)| CapturedDisplay {
            descriptor,
            image_path,
        })
        .collect();
    let result = Temporary::new("slice");
    compositor::composite_region(&captures, region.rect, None, &result.0)?;
    image::open(&result.0)
        .map(|im| im.into_rgba8())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cmd_start_scroll(app: AppHandle, capture_path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        let path = orch.committed_path(Some(&capture_path))?;
        let region = orch.last_region().ok_or("Missing region")?;
        let image = image::open(path).map_err(|e| e.to_string())?.into_rgba8();
        if image.width() < 12 || image.height() < 24 {
            return Err("Select a larger region".into());
        }
        if app.get_webview_window("scroll").is_some() {
            return Err("Already capturing".into());
        }
        let controls = WebviewWindowBuilder::new(&app, "scroll", WebviewUrl::App("scroll".into()))
            .title("EiSen")
            .always_on_top(true)
            .inner_size(440., 116.)
            .resizable(false)
            .skip_taskbar(true)
            .visible(false)
            .build()
            .map_err(|e| e.to_string())?;
        *STRIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(Strip {
            path: capture_path,
            region,
            source: orch.source_app(false),
            frame_height: image.height(),
            image,
        });
        if let Err(e) = controls.show() {
            let _ = controls.destroy();
            return Err(e.to_string());
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cmd_scroll_step(app: AppHandle, window: tauri::WebviewWindow) -> Result<u32, String> {
    if window.label() != "scroll" {
        return Err("inactive".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        let (path, region) = STRIP
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| (s.path.clone(), s.region.clone()))
            .ok_or("inactive")?;
        orch.committed_path(Some(&path))?;
        window.hide().map_err(|e| e.to_string())?;
        std::thread::sleep(std::time::Duration::from_millis(140));
        let result = grab(&region);
        let _ = window.show();
        let frame = result?;
        let mut guard = STRIP.lock().unwrap_or_else(|e| e.into_inner());
        let strip = guard
            .as_mut()
            .filter(|s| s.path == path)
            .ok_or("inactive")?;
        append(strip, &frame)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn cmd_scroll_finish(app: AppHandle, window: tauri::WebviewWindow) -> Result<(), String> {
    if window.label() != "scroll" {
        return Err("inactive".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        let _claim = claim_capture_action(&orch)?;
        if let Some(editor) = app.get_webview_window("editor") {
            let _ = editor.show();
            let _ = editor.set_focus();
            return Err("editor".to_string());
        }
        let strip = STRIP
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or("inactive")?;
        if let Err(e) = open_image(&app, &orch, &strip.image, strip.source.clone()) {
            *STRIP.lock().unwrap_or_else(|e| e.into_inner()) = Some(strip);
            return Err(e);
        }
        window.destroy().map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn closed(app: &AppHandle) {
    let cancelled = STRIP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .is_some();
    if cancelled {
        let orch = app.state::<Arc<CaptureOrchestrator>>();
        capture::restore_editor_after_capture(app, &orch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_rows_are_merged_once() {
        let full = RgbaImage::from_fn(90, 230, |x, y| {
            image::Rgba([(x * y) as u8, (y * 13) as u8, x as u8, 255])
        });
        let slice = |y| image::imageops::crop_imm(&full, 0, y, 90, 100).to_image();
        let mut strip = Strip {
            path: String::new(),
            region: LastRegion {
                rect: crate::LogicalRect {
                    left: 0.,
                    top: 0.,
                    width: 90.,
                    height: 100.,
                },
                displays: vec![],
            },
            image: slice(0),
            frame_height: 100,
            source: None,
        };
        assert_eq!(append(&mut strip, &slice(0)), Err("same".into()));
        assert_eq!(append(&mut strip, &slice(65)), Ok(165));
        assert_eq!(append(&mut strip, &slice(130)), Ok(230));
        assert_eq!(strip.image, full);
        assert!(append(&mut strip, &RgbaImage::new(90, 100)).is_err());
        assert_eq!(strip.image, full);
    }
}
