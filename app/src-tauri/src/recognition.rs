//! Text and QR geometry normalized to the rendered snapshot's top-left corner.
use crate::tools::{decode, Temporary};
use serde::Serialize;

#[derive(Serialize, Debug)]
pub struct Block {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub qr: bool,
}

pub fn plain(blocks: Vec<Block>) -> String {
    blocks
        .into_iter()
        .map(|b| b.text)
        .collect::<Vec<_>>()
        .join("\n")
}

fn detect(bytes: &[u8]) -> Result<(Temporary, Vec<Block>), String> {
    let image = decode(bytes)?;
    let file = Temporary::new("ocr");
    let (w, h) = image.dimensions();
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Expected PNG".into());
    }
    std::fs::write(&file.0, bytes).map_err(|err| err.to_string())?;
    crate::capture::restrict_permissions(&file.0);
    let gray = image::DynamicImage::ImageRgba8(image)
        .thumbnail(w.min(3000), h.min(3000))
        .into_luma8();
    let (w, h) = gray.dimensions();
    let mut prepared = rqrr::PreparedImage::prepare(gray);
    let mut codes = Vec::new();
    for grid in prepared.detect_grids() {
        if let Ok((_, text)) = grid.decode() {
            let xs = grid.bounds.map(|p| p.x as f64 / w as f64);
            let ys = grid.bounds.map(|p| p.y as f64 / h as f64);
            let x = xs.into_iter().fold(1.0, f64::min);
            let y = ys.into_iter().fold(1.0, f64::min);
            codes.push(Block {
                x,
                y,
                width: xs.into_iter().fold(0.0, f64::max) - x,
                height: ys.into_iter().fold(0.0, f64::max) - y,
                text,
                qr: true,
            });
        }
    }
    Ok((file, codes))
}

#[tauri::command]
pub async fn cmd_recognize(bytes: Vec<u8>) -> Result<Vec<Block>, String> {
    let (file, mut codes) = tauri::async_runtime::spawn_blocking(move || detect(&bytes))
        .await
        .map_err(|e| e.to_string())??;
    #[cfg(target_os = "macos")]
    let text = tauri::async_runtime::spawn_blocking(move || {
        crate::platform::mac_adapter::recognize_blocks(&file.0)
    })
    .await
    .map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    let text = crate::platform::windows_adapter::recognize_blocks(&file.0).await;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let text: Result<Vec<Block>, String> = Err("Native OCR unavailable".into());
    match text {
        Ok(lines) => codes.extend(lines),
        Err(e) if codes.is_empty() => return Err(e),
        Err(_) => {}
    }
    Ok(codes)
}

#[tauri::command]
pub fn cmd_write_text(app: tauri::AppHandle, text: String) -> Result<(), String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}
