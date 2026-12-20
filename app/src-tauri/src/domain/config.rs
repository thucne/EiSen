use std::path::{Path, PathBuf};
use std::{fs, fs::OpenOptions, io, io::Write};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Lang {
    #[default]
    En,
    Vi,
}

/// Menu-bar tray copy. Kept next to `Lang` so native UI can localize without
/// pulling in the webview dictionaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuLabels {
    pub capture: &'static str,
    pub repeat_capture: &'static str,
    pub settings: &'static str,
    pub history: &'static str,
    pub check_updates: &'static str,
    pub quit: &'static str,
}

impl Lang {
    pub fn menu_labels(self) -> MenuLabels {
        match self {
            Lang::En => MenuLabels {
                capture: "Capture now",
                repeat_capture: "Capture previous region",
                settings: "Settings…",
                history: "History",
                check_updates: "Check for updates…",
                quit: "Quit",
            },
            Lang::Vi => MenuLabels {
                capture: "Chụp ngay",
                repeat_capture: "Chụp lại vùng trước",
                settings: "Cài đặt…",
                history: "Lịch sử",
                check_updates: "Kiểm tra cập nhật…",
                quit: "Thoát",
            },
        }
    }

    pub fn editor_title(self) -> &'static str {
        match self {
            Lang::En => "EiSen Editor",
            Lang::Vi => "EiSen Trình sửa",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HotkeyPreset {
    #[cfg_attr(target_os = "macos", default)]
    DoubleOption,
    DoubleShift,
    CmdShift4Mac,
    CtrlShift4Mac,
    PrtScMac,
    #[cfg_attr(not(target_os = "macos"), default)]
    PrtScnWin,
    CtrlShift5Win,
}

impl HotkeyPreset {
    pub fn default_mac() -> Self {
        HotkeyPreset::DoubleOption
    }
}

/// Freehand stroke smoothing level for pen and highlighter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PenSmoothing {
    Off,
    #[default]
    Medium,
    High,
}

fn default_thumbnail_duration() -> f64 {
    1.5
}

fn default_auto_check_updates() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub lang: Lang,
    pub save_dir: PathBuf,
    pub filename_template: String,
    pub launch_at_login: bool,
    pub hotkey: HotkeyPreset,
    pub play_sounds: bool,
    /// After a capture, show a preview instead of the plain confirmation.
    pub show_thumbnail: bool,
    pub pen_smoothing: PenSmoothing,
    #[serde(default = "default_thumbnail_duration")]
    pub thumbnail_duration: f64,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        let save_dir = default_save_dir();
        apply_env_overrides(
            AppConfig {
                lang: Lang::default(),
                save_dir,
                filename_template: String::new(),
                launch_at_login: false,
                hotkey: HotkeyPreset::default(),
                play_sounds: true,
                show_thumbnail: true,
                pen_smoothing: PenSmoothing::default(),
                thumbnail_duration: 3.0,
                auto_check_updates: true,
            },
            &|k| std::env::var(k).ok(),
        )
    }
}

/// Select the first existing directory from the platform-provided candidates.
/// The final fallback is kept injectable so selection behavior can be tested
/// without changing process-global environment variables.
fn select_default_save_dir<I>(candidates: I, fallback: PathBuf) -> PathBuf
where
    I: IntoIterator<Item = Option<PathBuf>>,
{
    candidates
        .into_iter()
        .flatten()
        .find(|path| path.is_dir())
        .unwrap_or(fallback)
}

#[cfg(target_os = "windows")]
fn default_save_dir() -> PathBuf {
    // `dirs` uses Windows known-folder APIs, so a redirected Desktop (for
    // example, OneDrive) is returned instead of inferring `%USERPROFILE%\Desktop`.
    // Documents, the profile, and local app data are durable user locations
    // that keep ordinary profiles out of the TEMP directory.
    select_default_save_dir(
        [
            dirs::desktop_dir(),
            dirs::document_dir(),
            dirs::home_dir(),
            dirs::data_local_dir(),
        ],
        std::env::temp_dir(),
    )
}

#[cfg(not(target_os = "windows"))]
fn default_save_dir() -> PathBuf {
    // Preserve the existing macOS/Linux behavior and environment precedence.
    let desktop = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|home| home.join("Desktop"));
    select_default_save_dir([desktop], std::env::temp_dir())
}

/// Parses a hotkey preset name exactly as serialized ("DoubleOption", ...).
fn parse_hotkey_preset(s: &str) -> Option<HotkeyPreset> {
    match s.trim() {
        "DoubleOption" => Some(HotkeyPreset::DoubleOption),
        "DoubleShift" => Some(HotkeyPreset::DoubleShift),
        "CmdShift4Mac" => Some(HotkeyPreset::CmdShift4Mac),
        "CtrlShift4Mac" => Some(HotkeyPreset::CtrlShift4Mac),
        "PrtScMac" => Some(HotkeyPreset::PrtScMac),
        "PrtScnWin" => Some(HotkeyPreset::PrtScnWin),
        "CtrlShift5Win" => Some(HotkeyPreset::CtrlShift5Win),
        _ => None,
    }
}

/// Applies EISEN_* environment overrides to a freshly-defaulted config.
/// Injection-based so tests never mutate process-global state.
fn apply_env_overrides(mut cfg: AppConfig, getenv: &dyn Fn(&str) -> Option<String>) -> AppConfig {
    if let Some(dir) = getenv("EISEN_SAVE_DIR").filter(|s| !s.trim().is_empty()) {
        cfg.save_dir = PathBuf::from(dir.trim());
    }
    if let Some(lang) = getenv("EISEN_DEFAULT_LANG").as_deref().map(str::trim) {
        match lang {
            "En" | "en" => cfg.lang = Lang::En,
            "Vi" | "vi" => cfg.lang = Lang::Vi,
            _ => {}
        }
    }
    if let Some(preset) = getenv("EISEN_HOTKEY_PRESET")
        .as_deref()
        .and_then(parse_hotkey_preset)
    {
        cfg.hotkey = preset;
    }
    cfg
}

/// Loads config from `path`; missing or corrupt files fall back to defaults.
pub fn load(path: &Path) -> AppConfig {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Persists `cfg` as pretty JSON; `Ok(())` on success.
pub fn save(path: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    let json = serde_json::to_string_pretty(cfg).map_err(std::io::Error::other)?;
    write_atomic(path, json.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut temporary = None;
    for attempt in 0..32u32 {
        let candidate = parent.join(format!(".config-{}-{attempt}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }

    let (temporary_path, mut file) = temporary.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "could not reserve a config snapshot in {}",
                parent.display()
            ),
        )
    })?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary_path, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_config_defaults_pen_smoothing_to_medium() {
        let cfg: AppConfig = serde_json::from_str(r#"{"play_sounds":false}"#).unwrap();
        assert_eq!(cfg.pen_smoothing, PenSmoothing::Medium);
        assert!(!cfg.play_sounds);
        assert!(
            cfg.show_thumbnail,
            "configs from before the thumbnail keep it on"
        );
        assert_eq!(cfg.thumbnail_duration, 1.5);
        assert!(
            cfg.auto_check_updates,
            "configs from before updater default auto_check_updates to true"
        );
    }

    #[test]
    fn pen_smoothing_roundtrips_as_variant_name() {
        let cfg = AppConfig {
            pen_smoothing: PenSmoothing::High,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains("\"pen_smoothing\":\"High\""));
        let back: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.pen_smoothing, PenSmoothing::High);
    }

    #[test]
    fn config_corrupt_json_returns_defaults() {
        let p = std::env::temp_dir().join("eisen-bad.json");
        std::fs::write(&p, b"not json").unwrap();
        let cfg = load(&p);
        assert_eq!(cfg.hotkey, HotkeyPreset::default());
    }

    #[test]
    fn config_load_missing_returns_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = load(&dir.path().join("missing.json"));
        assert_eq!(cfg, AppConfig::default());
    }

    #[test]
    fn config_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("cfg.json");
        let want = AppConfig {
            lang: Lang::Vi,
            filename_template: String::new(),
            save_dir: dir.path().join("shots"),
            launch_at_login: true,
            hotkey: HotkeyPreset::PrtScMac, // roundtrip test uses PrtScMac
            play_sounds: true,
            show_thumbnail: true,
            pen_smoothing: PenSmoothing::default(),
            thumbnail_duration: 3.0,
            auto_check_updates: false,
        };
        save(&p, &want).unwrap();
        assert_eq!(load(&p), want);

        let replacement = AppConfig {
            lang: Lang::En,
            thumbnail_duration: 8.0,
            ..want.clone()
        };
        save(&p, &replacement).unwrap();
        assert_eq!(load(&p), replacement);
        let serialized = std::fs::read_to_string(&p).unwrap();
        assert!(serialized.starts_with("{\n  \"lang\""));
    }

    #[test]
    fn failed_atomic_config_replacement_cleans_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.json");
        std::fs::create_dir(&path).unwrap();

        assert!(save(&path, &AppConfig::default()).is_err());
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(&format!(".config-{}-", std::process::id()))
            })
            .count();
        assert_eq!(leftovers, 0);
        assert!(path.is_dir());
    }

    #[test]
    fn failed_temp_reservation_keeps_the_existing_config_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cfg.json");
        let original = b"previous config";
        std::fs::write(&path, original).unwrap();
        for attempt in 0..32u32 {
            std::fs::create_dir(
                dir.path()
                    .join(format!(".config-{}-{attempt}.tmp", std::process::id())),
            )
            .unwrap();
        }

        assert!(save(&path, &AppConfig::default()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn parse_hotkey_preset_accepts_all_serialized_names() {
        let cases = [
            ("DoubleOption", HotkeyPreset::DoubleOption),
            ("DoubleShift", HotkeyPreset::DoubleShift),
            ("CmdShift4Mac", HotkeyPreset::CmdShift4Mac),
            ("CtrlShift4Mac", HotkeyPreset::CtrlShift4Mac),
            ("PrtScMac", HotkeyPreset::PrtScMac),
            ("PrtScnWin", HotkeyPreset::PrtScnWin),
            ("CtrlShift5Win", HotkeyPreset::CtrlShift5Win),
        ];
        for (name, want) in cases {
            assert_eq!(parse_hotkey_preset(name), Some(want));
        }
        assert_eq!(parse_hotkey_preset("Bogus"), None);
        assert_eq!(parse_hotkey_preset(""), None);
    }

    #[test]
    fn env_overrides_apply_all_three_vars() {
        let getenv = |k: &str| match k {
            "EISEN_SAVE_DIR" => Some("  /tmp/eisen shots  ".to_string()),
            "EISEN_DEFAULT_LANG" => Some("Vi".to_string()),
            "EISEN_HOTKEY_PRESET" => Some("CtrlShift4Mac".to_string()),
            _ => None,
        };
        let cfg = apply_env_overrides(AppConfig::default(), &getenv);
        assert_eq!(cfg.save_dir, PathBuf::from("/tmp/eisen shots"));
        assert_eq!(cfg.lang, Lang::Vi);
        assert_eq!(cfg.hotkey, HotkeyPreset::CtrlShift4Mac);
        assert!(cfg.play_sounds);
    }

    #[test]
    fn default_selector_uses_redirected_desktop_when_present() {
        let root = tempfile::tempdir().unwrap();
        let redirected_desktop = root.path().join("OneDrive").join("Desktop");
        let documents = root.path().join("Documents");
        std::fs::create_dir_all(&redirected_desktop).unwrap();
        std::fs::create_dir_all(&documents).unwrap();
        let fallback = root.path().join("fallback");

        let selected = select_default_save_dir(
            [Some(redirected_desktop.clone()), Some(documents), None],
            fallback,
        );

        assert_eq!(selected, redirected_desktop);
    }

    #[test]
    fn default_selector_uses_existing_documents_when_desktop_is_missing() {
        let root = tempfile::tempdir().unwrap();
        let missing_desktop = root.path().join("missing").join("Desktop");
        let documents = root.path().join("Documents");
        let profile = root.path().join("Profile");
        std::fs::create_dir_all(&documents).unwrap();
        std::fs::create_dir_all(&profile).unwrap();
        let fallback = root.path().join("fallback");

        let selected = select_default_save_dir(
            [
                Some(missing_desktop),
                Some(documents.clone()),
                Some(profile),
            ],
            fallback,
        );

        assert_eq!(selected, documents);
    }

    #[test]
    fn default_selector_uses_existing_profile_before_fallback() {
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("Profile");
        let fallback = root.path().join("fallback");
        std::fs::create_dir_all(&profile).unwrap();

        let selected =
            select_default_save_dir([None, None, Some(profile.clone())], fallback.clone());

        assert_eq!(selected, profile);
        assert_ne!(selected, fallback);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_default_save_dir_uses_existing_durable_known_folder() {
        let selected = default_save_dir();
        let temp = std::env::temp_dir();

        assert!(
            selected.is_dir(),
            "Windows default save directory must exist: {}",
            selected.display()
        );
        assert!(
            !selected.starts_with(&temp),
            "Windows default save directory must not fall back to TEMP: {}",
            selected.display()
        );

        if let Some(desktop) = dirs::desktop_dir().filter(|path| path.is_dir()) {
            assert_eq!(
                selected, desktop,
                "an existing Windows known-folder Desktop must take precedence"
            );
        }
    }

    #[test]
    fn env_save_dir_override_wins_over_default_selection() {
        let root = tempfile::tempdir().unwrap();
        let desktop = root.path().join("Desktop");
        let explicit = root.path().join("Explicit");
        std::fs::create_dir_all(&desktop).unwrap();

        let base = AppConfig {
            lang: Lang::En,
            filename_template: String::new(),
            save_dir: select_default_save_dir([Some(desktop)], std::env::temp_dir()),
            launch_at_login: false,
            hotkey: HotkeyPreset::default(),
            play_sounds: true,
            show_thumbnail: true,
            pen_smoothing: PenSmoothing::default(),
            thumbnail_duration: 1.5,
            auto_check_updates: true,
        };
        let cfg = apply_env_overrides(base, &|key| match key {
            "EISEN_SAVE_DIR" => Some(format!("  {}  ", explicit.display())),
            _ => None,
        });

        assert_eq!(cfg.save_dir, explicit);
    }

    #[test]
    fn env_overrides_reject_invalid_values() {
        let base = AppConfig {
            lang: Lang::En,
            filename_template: String::new(),
            save_dir: PathBuf::from("/keep"),
            launch_at_login: false,
            hotkey: HotkeyPreset::PrtScMac,
            play_sounds: true,
            show_thumbnail: true,
            pen_smoothing: PenSmoothing::default(),
            thumbnail_duration: 1.5,
            auto_check_updates: true,
        };
        let getenv = |k: &str| match k {
            "EISEN_DEFAULT_LANG" => Some("Fr".to_string()),
            "EISEN_HOTKEY_PRESET" => Some("Bogus".to_string()),
            _ => None,
        };
        let cfg = apply_env_overrides(base.clone(), &getenv);
        assert_eq!(cfg.lang, Lang::En);
        assert_eq!(cfg.hotkey, HotkeyPreset::PrtScMac);
        assert_eq!(cfg.save_dir, PathBuf::from("/keep"));
        assert!(cfg.play_sounds);
    }

    #[test]
    fn env_override_blank_save_dir_is_ignored() {
        let base = AppConfig {
            lang: Lang::En,
            filename_template: String::new(),
            save_dir: PathBuf::from("/keep"),
            launch_at_login: false,
            hotkey: HotkeyPreset::DoubleOption,
            play_sounds: true,
            show_thumbnail: true,
            pen_smoothing: PenSmoothing::default(),
            thumbnail_duration: 1.5,
            auto_check_updates: true,
        };
        let getenv = |k: &str| match k {
            "EISEN_SAVE_DIR" => Some("   ".to_string()),
            _ => None,
        };
        let cfg = apply_env_overrides(base, &getenv);
        assert_eq!(cfg.save_dir, PathBuf::from("/keep"));
    }

    #[test]
    fn native_copy_follows_lang() {
        let en = Lang::En.menu_labels();
        assert_eq!(en.capture, "Capture now");
        assert_eq!(en.repeat_capture, "Capture previous region");
        assert_eq!(en.settings, "Settings…");
        assert_eq!(en.history, "History");
        assert_eq!(en.check_updates, "Check for updates…");
        assert_eq!(en.quit, "Quit");
        assert_eq!(Lang::En.editor_title(), "EiSen Editor");

        let vi = Lang::Vi.menu_labels();
        assert_eq!(vi.capture, "Chụp ngay");
        assert_eq!(vi.repeat_capture, "Chụp lại vùng trước");
        assert_eq!(vi.settings, "Cài đặt…");
        assert_eq!(vi.history, "Lịch sử");
        assert_eq!(vi.check_updates, "Kiểm tra cập nhật…");
        assert_eq!(vi.quit, "Thoát");
        assert_eq!(Lang::Vi.editor_title(), "EiSen Trình sửa");
    }

    #[test]
    fn env_overrides_without_env_vars_leave_config_untouched() {
        let base = AppConfig {
            lang: Lang::Vi,
            filename_template: String::new(),
            save_dir: PathBuf::from("/unchanged"),
            launch_at_login: true,
            hotkey: HotkeyPreset::DoubleShift,
            play_sounds: false,
            show_thumbnail: true,
            pen_smoothing: PenSmoothing::default(),
            thumbnail_duration: 1.5,
            auto_check_updates: true,
        };
        let cfg = apply_env_overrides(base.clone(), &|_| None);
        assert_eq!(cfg, base);
    }
}
