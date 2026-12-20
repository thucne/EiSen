use std::path::{Path, PathBuf};

/// Formats a timestamp as `"YYYYMMDD_HHMMSS"` (all components zero-padded).
pub fn build_timestamp(y: u32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> String {
    format!("{:04}{:02}{:02}_{:02}{:02}{:02}", y, mo, d, h, mi, s)
}

/// Format in the local timezone. No user input can introduce a directory,
/// Windows device name, drive prefix or alternate extension.
pub fn filename(template: &str) -> String {
    let now = chrono::Local::now();
    let date = now.format("%Y%m%d").to_string();
    let time = now.format("%H%M%S").to_string();
    render_filename(template, &date, &time)
}

pub fn default_filename() -> String {
    filename("")
}

fn render_filename(template: &str, date: &str, time: &str) -> String {
    let expanded = template.trim().replace("{date}", date).replace("{time}", time);
    let stem: String = expanded.chars().filter(|c| c.is_alphanumeric() || " _-".contains(*c)).take(60).collect();
    let stem = stem.trim();
    let upper = stem.to_ascii_uppercase();
    if stem.is_empty() || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.starts_with("COM") || upper.starts_with("LPT")) && upper.chars().count() == 4 {
        format!("EiSen_{date}_{time}.png")
    } else {
        format!("{stem}.png")
    }
}

/// Returns `dir/desired` if it does not exist; otherwise inserts `_1`, `_2`, ...
/// before the extension until a free name is found.
pub fn unique_path(dir: &Path, desired: &str) -> PathBuf {
    let first = dir.join(desired);
    if !path_entry_exists(&first) {
        return first;
    }
    let (stem, ext) = match desired.rsplit_once('.') {
        Some((stem, ext)) => (stem, format!(".{}", ext)),
        None => (desired, String::new()),
    };
    for n in 1u32.. {
        let candidate = dir.join(format!("{}_{}{}", stem, n, ext));
        if !path_entry_exists(&candidate) {
            return candidate;
        }
    }
    unreachable!("u32 collision counter exhausted")
}

fn path_entry_exists(path: &Path) -> bool {
    // `Path::exists` follows symlinks and reports false for dangling ones.
    // A dangling symlink still occupies the name and `create_new` will reject
    // it, so inspect the directory entry itself.
    std::fs::symlink_metadata(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_suffix_on_exists() {
        let dir = std::env::temp_dir().join("eisen-naming-test");
        std::fs::create_dir_all(&dir).unwrap();
        let first = dir.join("s.png");
        std::fs::write(&first, b"a").unwrap();
        let got = unique_path(&dir, "s.png");
        assert_eq!(got, dir.join("s_1.png"));
    }

    #[test]
    fn build_timestamp_zero_pads() {
        assert_eq!(build_timestamp(2026, 8, 2, 9, 5, 7), "20260802_090507");
        assert_eq!(build_timestamp(2026, 12, 31, 23, 59, 59), "20261231_235959");
    }

    #[test]
    fn default_filename_matches_spec_format() {
        let name = default_filename();
        assert!(name.starts_with("EiSen_"));
        assert!(name.ends_with(".png"));
        assert_eq!(name.len(), "EiSen_".len() + 8 + 1 + 6 + ".png".len());
        let stamp = &name["EiSen_".len()..name.len() - ".png".len()];
        assert!(stamp.as_bytes().iter().enumerate().all(|(i, b)| {
            if i == 8 {
                *b == b'_'
            } else {
                b.is_ascii_digit()
            }
        }));
    }

    #[test]
    fn templates_are_single_portable_components() {
        assert_eq!(render_filename("Bug-{date} {time}", "123", "456"), "Bug-123 456.png");
        assert_eq!(render_filename("../CON", "123", "456"), "EiSen_123_456.png");
        assert_eq!(render_filename("C:/foo\\bar", "123", "456"), "Cfoobar.png");
    }

    #[test]
    fn unique_path_increments_past_existing_collisions() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("s.png"), b"a").unwrap();
        std::fs::write(dir.path().join("s_1.png"), b"b").unwrap();
        assert_eq!(unique_path(dir.path(), "s.png"), dir.path().join("s_2.png"));
    }

    #[test]
    fn unique_path_returns_desired_when_free() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_path(dir.path(), "s.png"), dir.path().join("s.png"));
    }

    #[cfg(unix)]
    #[test]
    fn unique_path_skips_dangling_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), dir.path().join("s.png")).unwrap();
        assert_eq!(unique_path(dir.path(), "s.png"), dir.path().join("s_1.png"));
    }
}
