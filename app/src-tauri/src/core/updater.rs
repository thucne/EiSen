use std::fs;
use std::path::Path;
use std::sync::{atomic::AtomicBool, Mutex};

use serde::Serialize;
use tauri::AppHandle;

#[cfg(feature = "updater")]
use std::path::PathBuf;
#[cfg(feature = "updater")]
use std::sync::{atomic::Ordering, Arc};
#[cfg(feature = "updater")]
use std::time::{Duration, SystemTime, UNIX_EPOCH};
#[cfg(feature = "updater")]
use tauri::{Emitter, Manager};
#[cfg(feature = "updater")]
use tauri_plugin_updater::UpdaterExt;

pub const AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
const LAST_CHECK_FILE: &str = "last-update-check";
#[cfg(feature = "updater")]
const STARTUP_CHECK_DELAY_SECS: u64 = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UpdaterStatus {
    pub supported: bool,
    pub state: String,
    pub update: Option<UpdateInfo>,
    pub error: Option<String>,
    pub progress: Option<f64>,
}

impl UpdaterStatus {
    pub fn initial() -> Self {
        Self {
            supported: is_supported(),
            state: "idle".to_string(),
            update: None,
            error: None,
            progress: None,
        }
    }

    #[cfg(feature = "updater")]
    fn with_state(
        state: &str,
        update: Option<UpdateInfo>,
        error: Option<String>,
        progress: Option<f64>,
    ) -> Self {
        Self {
            supported: is_supported(),
            state: state.to_string(),
            update,
            error,
            progress,
        }
    }
}

/// Returns `true` when running inside a Windows MSIX / AppX package container
/// (Microsoft Store distribution manages updates externally).
pub fn is_packaged_msix() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows::core::s;
        use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS};
        use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

        type FarProc = unsafe extern "system" fn() -> isize;
        type GetCurrentPackageFullNameFn =
            unsafe extern "system" fn(*mut u32, *mut u16) -> u32;

        for dll in [s!("kernelbase.dll"), s!("kernel32.dll")] {
            let Ok(module) = (unsafe { GetModuleHandleA(dll) }) else {
                continue;
            };
            if let Some(proc) = unsafe { GetProcAddress(module, s!("GetCurrentPackageFullName")) } {
                let func = unsafe {
                    std::mem::transmute::<FarProc, GetCurrentPackageFullNameFn>(proc)
                };
                let mut len = 0u32;
                let status = unsafe { func(&mut len, std::ptr::null_mut()) };
                return status == ERROR_INSUFFICIENT_BUFFER.0 || status == ERROR_SUCCESS.0;
            }
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Whether in-app updates via GitHub Releases are compiled in and permitted on
/// this runtime distribution.
pub fn is_supported() -> bool {
    cfg!(feature = "updater") && !is_packaged_msix()
}

pub fn should_auto_check(
    supported: bool,
    auto_check_enabled: bool,
    last_check_epoch: Option<u64>,
    now_epoch: u64,
) -> bool {
    if !supported || !auto_check_enabled {
        return false;
    }
    match last_check_epoch {
        None => true,
        Some(prev) => now_epoch.saturating_sub(prev) >= AUTO_CHECK_INTERVAL_SECS,
    }
}

#[cfg(feature = "updater")]
struct InFlightGuard<'a>(&'a AtomicBool);

#[cfg(feature = "updater")]
impl<'a> InFlightGuard<'a> {
    fn acquire(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| Self(flag))
    }
}

#[cfg(feature = "updater")]
impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub struct UpdaterManager {
    status: Mutex<UpdaterStatus>,
    #[cfg(feature = "updater")]
    in_flight: AtomicBool,
    #[cfg(not(feature = "updater"))]
    _in_flight: AtomicBool,
}

impl Default for UpdaterManager {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdaterManager {
    pub fn new() -> Self {
        Self {
            status: Mutex::new(UpdaterStatus::initial()),
            #[cfg(feature = "updater")]
            in_flight: AtomicBool::new(false),
            #[cfg(not(feature = "updater"))]
            _in_flight: AtomicBool::new(false),
        }
    }

    pub fn snapshot(&self) -> UpdaterStatus {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[cfg(feature = "updater")]
    fn publish(&self, app: &AppHandle, next: UpdaterStatus) -> UpdaterStatus {
        {
            let mut guard = self.status.lock().unwrap_or_else(|e| e.into_inner());
            *guard = next.clone();
        }
        let _ = app.emit("update-status", &next);
        next
    }

    #[cfg(feature = "updater")]
    pub async fn check(&self, app: &AppHandle) -> Result<UpdaterStatus, String> {
        if !is_supported() {
            return Ok(self.snapshot());
        }
        let Some(_guard) = InFlightGuard::acquire(&self.in_flight) else {
            return Ok(self.snapshot());
        };
        let previous_update = self.snapshot().update;
        self.publish(
            app,
            UpdaterStatus::with_state("checking", previous_update, None, None),
        );

        let updater = match app.updater() {
            Ok(u) => u,
            Err(err) => {
                let msg = err.to_string();
                return Ok(self.publish(app, UpdaterStatus::with_state("error", None, Some(msg), None)));
            }
        };

        let next = match updater.check().await {
            Ok(Some(update)) => {
                if let Some(path) = last_check_path(app) {
                    let _ = write_last_check_at(&path, now_epoch());
                }
                let info = UpdateInfo {
                    version: update.version,
                    notes: update.body,
                };
                UpdaterStatus::with_state("available", Some(info), None, None)
            }
            Ok(None) => {
                if let Some(path) = last_check_path(app) {
                    let _ = write_last_check_at(&path, now_epoch());
                }
                UpdaterStatus::with_state("up_to_date", None, None, None)
            }
            Err(err) => UpdaterStatus::with_state("error", None, Some(err.to_string()), None),
        };
        Ok(self.publish(app, next))
    }

    #[cfg(not(feature = "updater"))]
    pub async fn check(&self, _app: &AppHandle) -> Result<UpdaterStatus, String> {
        Ok(self.snapshot())
    }

    #[cfg(feature = "updater")]
    pub async fn install(&self, app: &AppHandle) -> Result<(), String> {
        if !is_supported() {
            return Err("Updates are managed by the Microsoft Store.".to_string());
        }
        let Some(_guard) = InFlightGuard::acquire(&self.in_flight) else {
            return Err("An update operation is already in progress.".to_string());
        };
        let updater = match app.updater() {
            Ok(u) => u,
            Err(err) => {
                let msg = err.to_string();
                self.publish(app, UpdaterStatus::with_state("error", None, Some(msg.clone()), None));
                return Err(msg);
            }
        };

        let update = match updater.check().await {
            Ok(Some(update)) => update,
            Ok(None) => {
                if let Some(path) = last_check_path(app) {
                    let _ = write_last_check_at(&path, now_epoch());
                }
                self.publish(app, UpdaterStatus::with_state("up_to_date", None, None, None));
                return Ok(());
            }
            Err(err) => {
                let msg = err.to_string();
                self.publish(app, UpdaterStatus::with_state("error", None, Some(msg.clone()), None));
                return Err(msg);
            }
        };

        let info = UpdateInfo {
            version: update.version.clone(),
            notes: update.body.clone(),
        };
        self.publish(
            app,
            UpdaterStatus::with_state("downloading", Some(info.clone()), None, Some(0.0)),
        );

        let mut downloaded: u64 = 0;
        let mut last_pct: Option<u8> = Some(0);
        let result = update
            .download_and_install(
                |chunk_len, content_len| {
                    downloaded = downloaded.saturating_add(chunk_len as u64);
                    let progress = content_len
                        .filter(|&len| len > 0)
                        .map(|len| (downloaded as f64 / len as f64).clamp(0.0, 1.0));
                    let next_pct = progress.map(|p| (p * 100.0).round() as u8);
                    if next_pct != last_pct {
                        last_pct = next_pct;
                        self.publish(
                            app,
                            UpdaterStatus::with_state(
                                "downloading",
                                Some(info.clone()),
                                None,
                                progress,
                            ),
                        );
                    }
                },
                || {
                    self.publish(
                        app,
                        UpdaterStatus::with_state("installing", Some(info.clone()), None, Some(1.0)),
                    );
                },
            )
            .await;

        match result {
            Ok(()) => app.restart(),
            Err(err) => {
                let msg = err.to_string();
                self.publish(
                    app,
                    UpdaterStatus::with_state("error", Some(info), Some(msg.clone()), None),
                );
                Err(msg)
            }
        }
    }

    #[cfg(not(feature = "updater"))]
    pub async fn install(&self, _app: &AppHandle) -> Result<(), String> {
        Err("Updates are managed by the Microsoft Store.".to_string())
    }
}

pub fn spawn_startup_check(app: AppHandle, auto_check_enabled: bool) {
    #[cfg(not(feature = "updater"))]
    {
        let _ = (&app, auto_check_enabled);
    }
    #[cfg(feature = "updater")]
    {
        let supported = is_supported();
        let last = last_check_path(&app).as_deref().and_then(read_last_check_at);
        if !should_auto_check(supported, auto_check_enabled, last, now_epoch()) {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(STARTUP_CHECK_DELAY_SECS));
            let manager = app.state::<Arc<UpdaterManager>>().inner().clone();
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(err) = manager.check(&handle).await {
                    eprintln!("[eisen] background update check failed: {err}");
                }
            });
        });
    }
}

#[cfg(feature = "updater")]
fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(feature = "updater")]
fn last_check_path(app: &AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(LAST_CHECK_FILE))
}

pub fn read_last_check_at(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()
}

pub fn write_last_check_at(path: &Path, epoch: u64) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(path, epoch.to_string()).map_err(|e| e.to_string())
}

pub fn timestamp_file_name() -> &'static str {
    LAST_CHECK_FILE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_check_respects_support_setting_and_cooldown() {
        let now = 1_700_100_000;
        assert!(!should_auto_check(false, true, None, now));
        assert!(!should_auto_check(true, false, None, now));
        assert!(should_auto_check(true, true, None, now));
        assert!(!should_auto_check(true, true, Some(now - 3600), now));
        assert!(should_auto_check(
            true,
            true,
            Some(now - AUTO_CHECK_INTERVAL_SECS),
            now
        ));
        assert!(should_auto_check(true, true, Some(now + 100), now) == false);
    }

    #[test]
    fn support_flag_matches_compiled_feature() {
        #[cfg(feature = "updater")]
        assert!(is_supported() || is_packaged_msix());
        #[cfg(not(feature = "updater"))]
        assert!(!is_supported());
    }

    #[test]
    fn last_check_timestamp_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("nested").join(timestamp_file_name());
        assert_eq!(read_last_check_at(&file), None);
        write_last_check_at(&file, 1_700_000_123).unwrap();
        assert_eq!(read_last_check_at(&file), Some(1_700_000_123));
    }

    #[test]
    fn manager_initial_status_matches_support() {
        let mgr = UpdaterManager::new();
        let status = mgr.snapshot();
        assert_eq!(status.supported, is_supported());
        assert_eq!(status.state, "idle");
        assert!(status.update.is_none());
        assert!(status.error.is_none());
        assert!(status.progress.is_none());
    }
}
