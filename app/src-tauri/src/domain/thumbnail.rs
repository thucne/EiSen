//! Bounded and versioned thumbnail/preview cache for verified captures.

use crate::core::history::{write_atomic, FileVersion};
use std::collections::{hash_map::DefaultHasher, HashSet};
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// Max thumbnail edge in px (cards are ~220 logical px; 2x for Retina).
pub const THUMB_MAX_WIDTH: u32 = 440;

fn cache_prefix(src: &Path) -> String {
    let mut hash = DefaultHasher::new();
    src.hash(&mut hash);
    format!("v2-{:016x}-", hash.finish())
}

fn cache_key(src: &Path, version: &FileVersion, limit: u32) -> String {
    format!("{}{}-{limit}.png", cache_prefix(src), version.key())
}

pub fn generate(src: &Path, thumb_dir: &Path) -> Result<PathBuf, String> {
    generate_limited(src, thumb_dir, THUMB_MAX_WIDTH)
}

pub fn generate_limited(src: &Path, thumb_dir: &Path, limit: u32) -> Result<PathBuf, String> {
    let version = FileVersion::read(src).ok_or_else(|| "the capture is unavailable".to_string())?;
    let cache_path = thumb_dir.join(cache_key(src, &version, limit));
    if std::fs::symlink_metadata(&cache_path).is_ok_and(|meta| meta.file_type().is_file()) {
        return Ok(cache_path);
    }

    let mut reader = image::ImageReader::open(src).map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|error| format!("failed to read capture: {error}"))?;
    let thumb = if image.width().max(image.height()) > limit {
        image.thumbnail(limit, limit)
    } else {
        image
    };
    let mut bytes = Cursor::new(Vec::new());
    thumb
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| format!("failed to encode thumbnail: {error}"))?;
    if FileVersion::read(src).as_ref() != Some(&version) {
        return Err("the capture changed while generating its thumbnail".into());
    }
    write_atomic(&cache_path, bytes.get_ref())?;
    Ok(cache_path)
}

/// Remove only managed cache PNGs, including obsolete cache versions.
pub fn prune<'a>(dir: &Path, paths: impl Iterator<Item = &'a Path>) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    let mut keep = HashSet::new();
    for path in paths {
        if let Some(version) = FileVersion::read(path) {
            keep.insert(cache_key(path, &version, THUMB_MAX_WIDTH));
            keep.insert(cache_key(path, &version, 1600));
        }
    }
    for file in files.flatten() {
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_suffix(".png") else {
            continue;
        };
        let managed = stem.strip_prefix("v2-").unwrap_or(stem);
        let mut parts = managed.split('-');
        let Some(digest) = parts.next() else { continue };
        if digest.is_empty()
            || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            || parts.clone().next().is_none()
            || !parts.all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            continue;
        }
        if !keep.contains(name) && file.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solid-color RGB source saved as PNG at the given size.
    fn write_png(path: &Path, width: u32, height: u32, value: [u8; 3]) {
        let mut img = image::RgbImage::new(width, height);
        for pixel in img.pixels_mut() {
            *pixel = value.into();
        }
        img.save(path).expect("save test png");
    }

    fn dimensions(path: &Path) -> (u32, u32) {
        image::ImageReader::open(path)
            .expect("open generated thumb")
            .into_dimensions()
            .expect("read png header")
    }

    #[test]
    fn thumbnail_generated_with_max_width_440() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("src.png");
        write_png(&src, 800, 600, [255, 0, 0]);

        let thumb_dir = tempfile::tempdir().expect("thumb tempdir");
        let thumb = generate(&src, thumb_dir.path()).expect("generate");
        assert_eq!(dimensions(&thumb), (440, 330), "aspect must be preserved");
    }

    #[test]
    fn small_source_not_upscaled() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("src.png");
        write_png(&src, 200, 100, [0, 255, 0]);

        let thumb_dir = tempfile::tempdir().expect("thumb tempdir");
        let thumb = generate(&src, thumb_dir.path()).expect("generate");
        assert_eq!(dimensions(&thumb), (200, 100));
    }

    #[test]
    fn second_call_hits_cache_path_equality() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("src.png");
        write_png(&src, 800, 600, [0, 0, 255]);

        let thumb_dir = tempfile::tempdir().expect("thumb tempdir");
        let first = generate(&src, thumb_dir.path()).expect("first generate");
        assert!(first.exists(), "cache file must exist after generation");

        let second = generate(&src, thumb_dir.path()).expect("second generate");
        assert_eq!(first, second, "repeat calls must hit the same cache path");
        let first_mtime = std::fs::metadata(&second)
            .expect("stat cache file")
            .modified()
            .expect("mtime of cache file");
        let second_mtime = std::fs::metadata(&first)
            .expect("stat cache file")
            .modified()
            .expect("mtime of cache file");
        assert_eq!(
            first_mtime, second_mtime,
            "cache hit must not rewrite the file"
        );
    }

    #[test]
    fn missing_source_errors() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("nope.png");
        let thumb_dir = tempfile::tempdir().expect("thumb tempdir");
        assert!(generate(&missing, thumb_dir.path()).is_err());
    }

    #[test]
    fn mtime_change_invalidates_cache_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("src.png");
        write_png(&src, 800, 600, [255, 255, 0]);

        let thumb_dir = tempfile::tempdir().expect("thumb tempdir");
        let first = generate(&src, thumb_dir.path()).expect("first generate");

        // Nanosecond mtimes on APFS make a short sleep reliable for forcing
        // a distinct mtime (no `filetime` dev-dep available).
        std::thread::sleep(std::time::Duration::from_millis(50));
        write_png(&src, 400, 300, [0, 255, 255]);

        let second = generate(&src, thumb_dir.path()).expect("second generate");
        assert_ne!(
            first, second,
            "an mtime bump must produce a fresh cache entry"
        );
    }

    #[test]
    fn tall_sources_fit_inside_the_thumbnail_bounds() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("capture.png");
        write_png(&source, 100, 1_000, [0, 255, 0]);
        let thumbnail = generate(&source, &dir.path().join("thumbnails")).unwrap();
        assert_eq!(dimensions(&thumbnail), (44, 440));
    }
}
