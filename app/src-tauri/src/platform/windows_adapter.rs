use crate::core::capture::ScreenProvider;
use crate::domain::display::DisplayDescriptor;
#[cfg(any(target_os = "windows", test))]
use crate::domain::display::DisplayGeometry;
#[cfg(any(target_os = "windows", test))]
use crate::domain::region::LogicalRect;
use std::path::{Path, PathBuf};

pub struct WindowsAdapter;

#[cfg(any(target_os = "windows", test))]
pub(crate) fn windows_monitor_to_descriptor(
    id: String,
    index: usize,
    geometry: DisplayGeometry,
    is_primary: bool,
) -> DisplayDescriptor {
    let scale = if geometry.scale.is_finite() && geometry.scale > 0.0 {
        geometry.scale
    } else {
        1.0
    };
    DisplayDescriptor {
        id,
        index,
        virtual_rect: LogicalRect {
            left: geometry.x as f64,
            top: geometry.y as f64,
            width: geometry.width as f64,
            height: geometry.height as f64,
        },
        pixel_width: geometry.width,
        pixel_height: geometry.height,
        scale,
        css_per_virtual: 1.0 / scale,
        pixels_per_virtual: 1.0,
        is_primary,
    }
}

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct ActiveScreen {
    capture_index: u32,
    geometry: DisplayGeometry,
}

#[cfg(target_os = "windows")]
static LAST_ACTIVE: std::sync::Mutex<Option<ActiveScreen>> = std::sync::Mutex::new(None);

#[cfg(target_os = "windows")]
fn get_cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_ok() {
            Some((pt.x, pt.y))
        } else {
            None
        }
    }
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn monitor_index_containing(
    point: (i32, i32),
    monitors: &[DisplayGeometry],
) -> Option<usize> {
    monitors.iter().position(|monitor| {
        point.0 >= monitor.x
            && point.0 < monitor.x.saturating_add(monitor.width as i32)
            && point.1 >= monitor.y
            && point.1 < monitor.y.saturating_add(monitor.height as i32)
    })
}

#[cfg(target_os = "windows")]
fn read_monitor_geometry(monitor: &xcap::Monitor) -> Result<DisplayGeometry, String> {
    Ok(DisplayGeometry {
        x: monitor.x().map_err(|e| format!("failed to read monitor x: {e}"))?,
        y: monitor.y().map_err(|e| format!("failed to read monitor y: {e}"))?,
        width: monitor
            .width()
            .map_err(|e| format!("failed to read monitor width: {e}"))?,
        height: monitor
            .height()
            .map_err(|e| format!("failed to read monitor height: {e}"))?,
        scale: monitor
            .scale_factor()
            .map_err(|e| format!("failed to read monitor scale: {e}"))? as f64,
    })
}

#[cfg(target_os = "windows")]
fn resolve_active_screen() -> Result<ActiveScreen, String> {
    let monitors = xcap::Monitor::all().map_err(|e| format!("failed to query monitors: {e}"))?;
    let geometries = monitors
        .iter()
        .map(read_monitor_geometry)
        .collect::<Result<Vec<_>, String>>()?;
    if geometries.is_empty() {
        return Err("no monitors found".to_string());
    }

    let cursor = get_cursor_pos().ok_or_else(|| "failed to read cursor position".to_string())?;
    let capture_index = monitor_index_containing(cursor, &geometries)
        .ok_or_else(|| "cursor is outside the enumerated monitor bounds".to_string())?;
    let geometry = geometries[capture_index];

    Ok(ActiveScreen {
        capture_index: capture_index as u32,
        geometry,
    })
}

#[cfg(target_os = "windows")]
fn resolve_and_store() -> Result<ActiveScreen, String> {
    let screen = resolve_active_screen()?;
    *LAST_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(screen);
    Ok(screen)
}

#[cfg(target_os = "windows")]
pub fn active_display_geometry() -> Option<DisplayGeometry> {
    LAST_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| s.geometry)
}

#[cfg(target_os = "windows")]
impl ScreenProvider for WindowsAdapter {
    fn capture_display(&self, display: u32, out: &Path) -> Result<(), String> {
        let monitors = xcap::Monitor::all().map_err(|e| format!("failed to query monitors: {e}"))?;
        let monitor = monitors
            .get(display as usize)
            .ok_or_else(|| format!("capture monitor index {display} is no longer available"))?;

        let img = monitor
            .capture_image()
            .map_err(|e| format!("failed to capture screen: {e}"))?;

        crate::core::compositor::write_uncompressed_rgba_png(
            img.as_raw(),
            img.width(),
            img.height(),
            out,
        )
        .map_err(|e| format!("failed to save capture image to disk: {e}"))?;

        Ok(())
    }

    fn active_display(&self) -> Result<u32, String> {
        resolve_and_store().map(|screen| screen.capture_index)
    }

    fn active_scale(&self) -> f64 {
        LAST_ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| s.geometry.scale)
            .or_else(|| resolve_and_store().ok().map(|screen| screen.geometry.scale))
            .unwrap_or(1.0)
    }

    fn active_geometry(&self) -> Option<DisplayGeometry> {
        active_display_geometry()
    }

    fn select_display(&self, target: DisplayGeometry) -> Option<u32> {
        let monitors = xcap::Monitor::all().ok()?;
        let geometries = monitors
            .iter()
            .map(read_monitor_geometry)
            .collect::<Result<Vec<_>, String>>()
            .ok()?;
        let index = crate::core::capture::matching_monitor_index(target, &geometries)?;
        let geometry = geometries[index];
        *LAST_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(ActiveScreen {
            capture_index: index as u32,
            geometry,
        });
        Some(index as u32)
    }

    fn list_displays(&self) -> Result<Vec<DisplayDescriptor>, String> {
        let monitors = xcap::Monitor::all().map_err(|e| format!("failed to query monitors: {e}"))?;
        if monitors.is_empty() {
            return Err("no monitors found".to_string());
        }
        let mut descriptors = Vec::with_capacity(monitors.len());
        for (index, monitor) in monitors.iter().enumerate() {
            let geometry = read_monitor_geometry(monitor)?;
            let name = monitor.name().unwrap_or_else(|_| format!("win-{index}"));
            let is_primary = monitor
                .is_primary()
                .unwrap_or(geometry.x == 0 && geometry.y == 0);
            let id = format!("{name}@{},{}", geometry.x, geometry.y);
            descriptors.push(windows_monitor_to_descriptor(
                id,
                index,
                geometry,
                is_primary,
            ));
        }
        Ok(descriptors)
    }

    fn cursor_virtual_point(&self) -> Option<(f64, f64)> {
        get_cursor_pos().map(|(x, y)| (x as f64, y as f64))
    }

    fn capture_displays(&self, displays: &[DisplayDescriptor], outs: &[PathBuf]) -> Result<(), String> {
        if displays.len() != outs.len() {
            return Err("display/output path count mismatch".to_string());
        }
        if displays.is_empty() {
            return Err("no monitors to capture".to_string());
        }
        let monitors = xcap::Monitor::all().map_err(|e| format!("failed to query monitors: {e}"))?;
        let geometries = monitors
            .iter()
            .map(read_monitor_geometry)
            .collect::<Result<Vec<_>, String>>()?;

        let mut grabs = Vec::with_capacity(displays.len());
        for (d, out) in displays.iter().zip(outs.iter()) {
            let target_geom = d.to_display_geometry();
            let monitor = crate::core::capture::matching_monitor_index(target_geom, &geometries)
                .and_then(|idx| monitors.get(idx))
                .or_else(|| monitors.get(d.index))
                .ok_or_else(|| format!("capture monitor {} is no longer available", d.id))?;
            let img = monitor
                .capture_image()
                .map_err(|e| format!("failed to capture screen {}: {e}", d.id))?;
            grabs.push((img, out.as_path()));
        }

        let results: Vec<Result<(), String>> = std::thread::scope(|s| {
            let handles: Vec<_> = grabs
                .iter()
                .map(|(img, out)| {
                    let path = *out;
                    s.spawn(move || {
                        crate::core::compositor::write_uncompressed_rgba_png(
                            img.as_raw(),
                            img.width(),
                            img.height(),
                            path,
                        )
                        .map_err(|e| format!("failed to save capture image to disk: {e}"))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err("PNG write panicked".to_string())))
                .collect()
        });

        if let Some(err) = results.into_iter().find_map(Result::err) {
            for out in outs {
                let _ = std::fs::remove_file(out);
            }
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
impl ScreenProvider for WindowsAdapter {
    fn capture_display(&self, _display: u32, _out: &Path) -> Result<(), String> {
        Err("WindowsAdapter is only supported on Windows".to_string())
    }

    fn active_display(&self) -> Result<u32, String> {
        Ok(0)
    }

    fn list_displays(&self) -> Result<Vec<DisplayDescriptor>, String> {
        Err("WindowsAdapter is only supported on Windows".to_string())
    }

    fn capture_displays(&self, _displays: &[DisplayDescriptor], _outs: &[PathBuf]) -> Result<(), String> {
        Err("WindowsAdapter is only supported on Windows".to_string())
    }
}

/// Extract text from an image file using native Windows.Media.Ocr engine.
#[cfg(target_os = "windows")]
pub async fn extract_text_from_image_path(path: &Path) -> Result<String, String> {
    recognize_blocks(path).await.map(crate::recognition::plain)
}

#[cfg(target_os = "windows")]
pub async fn recognize_blocks(path: &Path) -> Result<Vec<crate::recognition::Block>, String> {
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    let bytes = std::fs::read(path).map_err(|e| format!("failed to read image file: {e}"))?;

    let stream = InMemoryRandomAccessStream::new()
        .map_err(|e| format!("failed to create in-memory stream: {e}"))?;

    let writer = DataWriter::CreateDataWriter(&stream)
        .map_err(|e| format!("failed to create data writer: {e}"))?;
    writer
        .WriteBytes(&bytes)
        .map_err(|e| format!("failed to write image bytes: {e}"))?;
    writer
        .StoreAsync()
        .map_err(|e| format!("failed to store stream: {e}"))?
        .await
        .map_err(|e| format!("stream store failed: {e}"))?;
    writer
        .DetachStream()
        .map_err(|e| format!("failed to detach stream: {e}"))?;
    stream
        .Seek(0)
        .map_err(|e| format!("failed to seek stream to 0: {e}"))?;

    let decoder = BitmapDecoder::CreateAsync(&stream)
        .map_err(|e| format!("failed to create bitmap decoder: {e}"))?
        .await
        .map_err(|e| format!("bitmap decoder creation failed: {e}"))?;

    let bitmap = decoder
        .GetSoftwareBitmapAsync()
        .map_err(|e| format!("failed to get software bitmap: {e}"))?
        .await
        .map_err(|e| format!("software bitmap decode failed: {e}"))?;

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("failed to initialize Windows OCR engine: {e}"))?;

    let ocr_result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("failed to recognize text: {e}"))?
        .await
        .map_err(|e| format!("OCR recognition failed: {e}"))?;

    let lines = ocr_result
        .Lines()
        .map_err(|e| format!("failed to get recognized lines: {e}"))?;

    let width = f64::from(bitmap.PixelWidth().map_err(|e|e.to_string())?).max(1.);
    let height = f64::from(bitmap.PixelHeight().map_err(|e|e.to_string())?).max(1.);
    let mut extracted = Vec::new();
    for line in lines {
        if let Ok(text) = line.Text() {
            let s = text.to_string();
            if !s.trim().is_empty() {
                let (mut x,mut y,mut right,mut bottom)=(width,height,0.0f64,0.0f64);
                for word in line.Words().map_err(|e|e.to_string())? {
                    let r = word.BoundingRect().map_err(|e|e.to_string())?;
                    x=x.min(f64::from(r.X));
                    y=y.min(f64::from(r.Y));
                    right=right.max(f64::from(r.X+r.Width));
                    bottom=bottom.max(f64::from(r.Y+r.Height));
                }
                if right>x && bottom>y {
                    extracted.push(crate::recognition::Block{
                        text:s,x:x/width,y:y/height,width:(right-x)/width,height:(bottom-y)/height,qr:false
                    });
                }
            }
        }
    }

    Ok(extracted)
}

#[cfg(not(target_os = "windows"))]
pub async fn extract_text_from_image_path(_path: &Path) -> Result<String, String> {
    Err("Windows OCR is supported on Windows only".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_selects_the_monitor_containing_it() {
        let monitors = vec![
            DisplayGeometry {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
            },
            DisplayGeometry {
                x: 1920,
                y: 0,
                width: 2560,
                height: 1440,
                scale: 1.25,
            },
        ];
        assert_eq!(monitor_index_containing((2400, 700), &monitors), Some(1));
    }

    #[test]
    fn cursor_outside_all_monitors_does_not_fallback_silently() {
        let monitors = vec![DisplayGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        }];
        assert_eq!(monitor_index_containing((3000, 700), &monitors), None);
    }

    #[test]
    fn windows_descriptor_uses_physical_virtual_pixels_and_reciprocal_css_scale() {
        let desc = windows_monitor_to_descriptor(
            "DISPLAY2@-1920,0".to_string(),
            1,
            DisplayGeometry {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.5,
            },
            false,
        );
        assert_eq!(desc.virtual_rect.left, -1920.0);
        assert_eq!(desc.virtual_rect.width, 1920.0);
        assert!((desc.css_per_virtual - (1.0 / 1.5)).abs() < 1e-6);
        assert_eq!(desc.pixels_per_virtual, 1.0);
        assert_eq!(desc.to_display_geometry().x, -1920);
    }

    #[test]
    fn windows_adapter_capture_display_non_windows_fails_honestly() {
        #[cfg(not(target_os = "windows"))]
        {
            let adapter = WindowsAdapter;
            let temp_dir = tempfile::tempdir().unwrap();
            let path = temp_dir.path().join("test.png");
            let res = adapter.capture_display(0, &path);
            assert!(res.is_err());
        }
    }

    #[test]
    fn windows_ocr_non_windows_fails_honestly() {
        #[cfg(not(target_os = "windows"))]
        {
            let temp_dir = tempfile::tempdir().unwrap();
            let path = temp_dir.path().join("test.png");
            let fut = extract_text_from_image_path(&path);
            let res = tauri::async_runtime::block_on(fut);
            assert!(res.is_err());
        }
    }

    #[test]
    fn strip_windows_verbatim_prefix_normalizes_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Users\thuc\Desktop\a.png")),
            std::path::PathBuf::from(r"C:\Users\thuc\Desktop\a.png")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\a.png")),
            std::path::PathBuf::from(r"\\server\share\a.png")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"C:\Users\thuc\Desktop\a.png")),
            std::path::PathBuf::from(r"C:\Users\thuc\Desktop\a.png")
        );
    }
}

/// Strip Windows `\\?\` / `\\?\UNC\` verbatim prefixes added by
/// `std::fs::canonicalize`, because `explorer.exe /select` fails on them.
#[cfg(any(target_os = "windows", test))]
fn strip_windows_verbatim_prefix(path: &Path) -> std::path::PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = raw.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(local)
    } else {
        path.to_path_buf()
    }
}

/// Select a saved file in File Explorer. The path comes from a validated IPC
/// argument and is never passed through a shell. Explorer exits non-zero even
/// on success, so only a failed spawn counts as an error.
#[cfg(target_os = "windows")]
pub fn reveal_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let explorer_path = strip_windows_verbatim_prefix(path);
    std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", explorer_path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open File Explorer: {e}"))
}
