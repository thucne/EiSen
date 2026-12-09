use crate::domain::display::{DisplayDescriptor, VirtualDesktop};
use crate::domain::region::{LogicalRect, PixelRect};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct CapturedDisplay {
    pub descriptor: DisplayDescriptor,
    pub image_path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompositeOutput {
    pub rect: LogicalRect,
    pub logical_size: (f64, f64),
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub output_ppv: f64,
    pub anchor_scale: f64,
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) {}

/// Write raw RGBA8 pixels to an uncompressed PNG for fast intermediate full-screen captures.
pub(crate) fn write_uncompressed_rgba_png(
    rgba: &[u8],
    width: u32,
    height: u32,
    out: &Path,
) -> Result<(), String> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};

    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    restrict_permissions(out);
    PngEncoder::new_with_quality(
        std::io::BufWriter::with_capacity(1 << 20, file),
        CompressionType::Uncompressed,
        FilterType::NoFilter,
    )
    .write_image(rgba, width, height, ExtendedColorType::Rgba8)
    .map_err(|e| e.to_string())
}

pub(crate) fn crop_png(src: &Path, rect: &PixelRect, out: &Path) -> Result<(), String> {
    let mut img = image::open(src).map_err(|e| e.to_string())?;
    let (w, h) = (img.width(), img.height());
    let left = rect.left.min(w.saturating_sub(1));
    let top = rect.top.min(h.saturating_sub(1));
    let width = rect.width.min(w - left).max(1);
    let height = rect.height.min(h - top).max(1);
    img.crop(left, top, width, height)
        .save(out)
        .map_err(|e| e.to_string())?;
    restrict_permissions(out);
    Ok(())
}

/// Crop and, when spanning multiple displays, composite `rect` (in virtual desktop
/// coordinates) onto a transparent RGBA canvas at the highest intersected
/// `pixels_per_virtual` density.
pub fn composite_region(
    captures: &[CapturedDisplay],
    rect: LogicalRect,
    anchor_display_id: Option<&str>,
    out: &Path,
) -> Result<CompositeOutput, String> {
    if captures.is_empty() {
        return Err("no captured displays available".to_string());
    }
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return Err("selection rect must have positive width and height".to_string());
    }

    let intersected: Vec<(&CapturedDisplay, LogicalRect)> = captures
        .iter()
        .filter_map(|cap| {
            rect.intersect(cap.descriptor.virtual_rect)
                .map(|inter| (cap, inter))
        })
        .collect();
    if intersected.is_empty() {
        return Err("selection does not intersect any display".to_string());
    }

    let desktop = VirtualDesktop::new(
        captures
            .iter()
            .map(|c| c.descriptor.clone())
            .collect::<Vec<_>>(),
    );
    let anchor = desktop
        .resolve_anchor_display(anchor_display_id, rect, 0)
        .unwrap_or(&intersected[0].0.descriptor);
    let anchor_scale = if anchor.scale.is_finite() && anchor.scale > 0.0 {
        anchor.scale
    } else {
        1.0
    };

    const CONTAINMENT_EPS: f64 = 1e-3;
    if intersected.len() == 1 && intersected[0].0.descriptor.contains_rect(rect, CONTAINMENT_EPS) {
        let cap = intersected[0].0;
        let d = &cap.descriptor;
        let clamped = rect.clamp_to(d.virtual_rect);
        let local = LogicalRect {
            left: (clamped.left - d.virtual_rect.left).max(0.0),
            top: (clamped.top - d.virtual_rect.top).max(0.0),
            width: clamped.width,
            height: clamped.height,
        };
        let px = local.scale(d.pixels_per_virtual);
        let width = px.width.max(1);
        let height = px.height.max(1);
        let clamped_px = PixelRect {
            left: px.left,
            top: px.top,
            width,
            height,
        };
        crop_png(&cap.image_path, &clamped_px, out)?;
        let (actual_w, actual_h) = image::ImageReader::open(out)
            .ok()
            .and_then(|r| r.into_dimensions().ok())
            .unwrap_or((width, height));
        return Ok(CompositeOutput {
            rect: clamped,
            logical_size: (
                (actual_w as f64 / d.scale.max(1e-6)).max(1.0),
                (actual_h as f64 / d.scale.max(1e-6)).max(1.0),
            ),
            pixel_width: actual_w,
            pixel_height: actual_h,
            output_ppv: d.pixels_per_virtual,
            anchor_scale: d.scale,
        });
    }

    let output_ppv = intersected
        .iter()
        .map(|(cap, _)| cap.descriptor.pixels_per_virtual)
        .fold(0.0_f64, f64::max)
        .max(1e-6);

    let out_w = (rect.width * output_ppv).round().max(1.0) as u32;
    let out_h = (rect.height * output_ppv).round().max(1.0) as u32;
    let mut canvas = image::RgbaImage::from_pixel(out_w, out_h, image::Rgba([0, 0, 0, 0]));

    for (cap, inter) in &intersected {
        let d = &cap.descriptor;
        let src_ppv = d.pixels_per_virtual.max(1e-6);
        let src_img = image::open(&cap.image_path)
            .map_err(|e| format!("failed to open display capture {}: {e}", d.id))?
            .to_rgba8();
        let (img_w, img_h) = (src_img.width(), src_img.height());
        if img_w == 0 || img_h == 0 {
            continue;
        }

        let local_left = (inter.left - d.virtual_rect.left).max(0.0);
        let local_top = (inter.top - d.virtual_rect.top).max(0.0);
        let local_right = (inter.right() - d.virtual_rect.left).min(d.virtual_rect.width);
        let local_bottom = (inter.bottom() - d.virtual_rect.top).min(d.virtual_rect.height);

        let src_x = (local_left * src_ppv)
            .round()
            .clamp(0.0, img_w.saturating_sub(1) as f64) as u32;
        let src_y = (local_top * src_ppv)
            .round()
            .clamp(0.0, img_h.saturating_sub(1) as f64) as u32;
        let src_r = (local_right * src_ppv)
            .round()
            .clamp(src_x as f64, img_w as f64) as u32;
        let src_b = (local_bottom * src_ppv)
            .round()
            .clamp(src_y as f64, img_h as f64) as u32;
        let src_w = src_r.saturating_sub(src_x);
        let src_h = src_b.saturating_sub(src_y);
        if src_w == 0 || src_h == 0 {
            continue;
        }

        let dst_x = ((inter.left - rect.left) * output_ppv)
            .round()
            .clamp(0.0, out_w as f64) as u32;
        let dst_y = ((inter.top - rect.top) * output_ppv)
            .round()
            .clamp(0.0, out_h as f64) as u32;
        let dst_r = ((inter.right() - rect.left) * output_ppv)
            .round()
            .clamp(dst_x as f64, out_w as f64) as u32;
        let dst_b = ((inter.bottom() - rect.top) * output_ppv)
            .round()
            .clamp(dst_y as f64, out_h as f64) as u32;
        let dst_w = dst_r.saturating_sub(dst_x);
        let dst_h = dst_b.saturating_sub(dst_y);
        if dst_w == 0 || dst_h == 0 {
            continue;
        }

        let cropped = image::imageops::crop_imm(&src_img, src_x, src_y, src_w, src_h).to_image();
        if (src_w, src_h) != (dst_w, dst_h) {
            let resized = image::imageops::resize(
                &cropped,
                dst_w,
                dst_h,
                image::imageops::FilterType::CatmullRom,
            );
            image::imageops::replace(&mut canvas, &resized, dst_x as i64, dst_y as i64);
        } else {
            image::imageops::replace(&mut canvas, &cropped, dst_x as i64, dst_y as i64);
        }
    }

    canvas.save(out).map_err(|e| e.to_string())?;
    restrict_permissions(out);

    Ok(CompositeOutput {
        rect,
        logical_size: (
            (out_w as f64 / anchor_scale).max(1.0),
            (out_h as f64 / anchor_scale).max(1.0),
        ),
        pixel_width: out_w,
        pixel_height: out_h,
        output_ppv,
        anchor_scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn make_solid_png(dir: &Path, name: &str, w: u32, h: u32, color: Rgba<u8>) -> PathBuf {
        let path = dir.join(name);
        let img = RgbaImage::from_pixel(w, h, color);
        img.save(&path).unwrap();
        path
    }

    #[test]
    fn single_display_fast_path_preserves_exact_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let mut img = RgbaImage::from_pixel(200, 100, Rgba([10, 20, 30, 255]));
        img.put_pixel(40, 20, Rgba([255, 0, 128, 255]));
        let src = dir.path().join("d0.png");
        img.save(&src).unwrap();

        let cap = CapturedDisplay {
            descriptor: DisplayDescriptor {
                id: "0".to_string(),
                index: 0,
                virtual_rect: LogicalRect {
                    left: 0.0,
                    top: 0.0,
                    width: 100.0,
                    height: 50.0,
                },
                pixel_width: 200,
                pixel_height: 100,
                scale: 2.0,
                css_per_virtual: 1.0,
                pixels_per_virtual: 2.0,
                is_primary: true,
            },
            image_path: src,
        };
        let out = dir.path().join("out.png");
        let res = composite_region(
            &[cap],
            LogicalRect {
                left: 15.0,
                top: 5.0,
                width: 20.0,
                height: 20.0,
            },
            Some("0"),
            &out,
        )
        .unwrap();

        assert_eq!(res.pixel_width, 40);
        assert_eq!(res.pixel_height, 40);
        assert_eq!(res.logical_size, (20.0, 20.0));
        let opened = image::open(&out).unwrap().to_rgba8();
        // virtual (20, 10) -> pixel (40, 20); cropped origin is (30, 10), so pixel is at (10, 10)
        assert_eq!(*opened.get_pixel(10, 10), Rgba([255, 0, 128, 255]));
    }

    #[test]
    fn mixed_dpi_2x_and_1x_composites_at_2x_with_transparent_dead_zone() {
        let dir = tempfile::tempdir().unwrap();
        // Left Retina display: virtual [0..100, 0..100], 2x => 200x200 px (red)
        let p0 = make_solid_png(dir.path(), "d0.png", 200, 200, Rgba([220, 20, 20, 255]));
        // Right LoDPI display: virtual [100..200, 20..120], 1x => 100x100 px (blue)
        // Note top y=20 leaves dead zone [100..200, 0..20] above right display.
        let p1 = make_solid_png(dir.path(), "d1.png", 100, 100, Rgba([20, 20, 220, 255]));

        let captures = vec![
            CapturedDisplay {
                descriptor: DisplayDescriptor {
                    id: "mac-retina".to_string(),
                    index: 0,
                    virtual_rect: LogicalRect {
                        left: 0.0,
                        top: 0.0,
                        width: 100.0,
                        height: 100.0,
                    },
                    pixel_width: 200,
                    pixel_height: 200,
                    scale: 2.0,
                    css_per_virtual: 1.0,
                    pixels_per_virtual: 2.0,
                    is_primary: true,
                },
                image_path: p0,
            },
            CapturedDisplay {
                descriptor: DisplayDescriptor {
                    id: "ext-1x".to_string(),
                    index: 1,
                    virtual_rect: LogicalRect {
                        left: 100.0,
                        top: 20.0,
                        width: 100.0,
                        height: 100.0,
                    },
                    pixel_width: 100,
                    pixel_height: 100,
                    scale: 1.0,
                    css_per_virtual: 1.0,
                    pixels_per_virtual: 1.0,
                    is_primary: false,
                },
                image_path: p1,
            },
        ];

        let out = dir.path().join("composite.png");
        let res = composite_region(
            &captures,
            LogicalRect {
                left: 80.0,
                top: 0.0,
                width: 40.0,
                height: 40.0,
            },
            Some("ext-1x"),
            &out,
        )
        .unwrap();

        // Output is scaled at max ppv = 2.0 -> 80x80 px
        assert_eq!(res.output_ppv, 2.0);
        assert_eq!(res.pixel_width, 80);
        assert_eq!(res.pixel_height, 80);

        let rgba = image::open(&out).unwrap().to_rgba8();
        // Left half (x in 0..40) comes from Retina red display
        assert_eq!(*rgba.get_pixel(10, 10), Rgba([220, 20, 20, 255]));
        assert_eq!(*rgba.get_pixel(39, 70), Rgba([220, 20, 20, 255]));
        // Top-right quadrant (x in 40..80, y in 0..40) is dead zone -> transparent!
        assert_eq!(*rgba.get_pixel(60, 10), Rgba([0, 0, 0, 0]));
        // Bottom-right quadrant (x in 40..80, y in 40..80) comes from blue 1x display upscaled to 2x
        assert_eq!(*rgba.get_pixel(60, 60), Rgba([20, 20, 220, 255]));
    }

    #[test]
    fn selection_completely_outside_all_displays_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        let p0 = make_solid_png(dir.path(), "d0.png", 100, 100, Rgba([255, 255, 255, 255]));
        let cap = CapturedDisplay {
            descriptor: DisplayDescriptor {
                id: "0".to_string(),
                index: 0,
                virtual_rect: LogicalRect {
                    left: 0.0,
                    top: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                pixel_width: 100,
                pixel_height: 100,
                scale: 1.0,
                css_per_virtual: 1.0,
                pixels_per_virtual: 1.0,
                is_primary: true,
            },
            image_path: p0,
        };
        let out = dir.path().join("err.png");
        let err = composite_region(
            &[cap],
            LogicalRect {
                left: 500.0,
                top: 500.0,
                width: 50.0,
                height: 50.0,
            },
            None,
            &out,
        )
        .unwrap_err();
        assert!(err.contains("intersect"));
    }
}
