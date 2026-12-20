use crate::core::compositor::{self, CapturedDisplay};
pub use crate::domain::display::{DisplayDescriptor, DisplayGeometry, VirtualDesktop};
use crate::domain::region::{LogicalRect, PixelRect};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[cfg(any(target_os = "windows", test))]
pub(crate) fn matching_monitor_index(
    target: DisplayGeometry,
    monitors: &[DisplayGeometry],
) -> Option<usize> {
    monitors.iter().position(|monitor| {
        monitor.x == target.x
            && monitor.y == target.y
            && monitor.width == target.width
            && monitor.height == target.height
    })
}

pub(crate) fn display_geometry_from_tauri(monitor: &tauri::Monitor) -> DisplayGeometry {
    let position = monitor.position();
    let size = monitor.size();
    DisplayGeometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        scale: monitor.scale_factor(),
    }
}

pub trait ScreenProvider: Send + Sync {
    fn capture_display(&self, display: u32, out: &Path) -> Result<(), String>;
    fn active_display(&self) -> Result<u32, String>;
    /// Backing scale of the display `active_display` selected. Default 1.0
    /// keeps stub tests pixel-sized unless they call `set_scale`.
    fn active_scale(&self) -> f64 {
        1.0
    }
    /// Geometry of the display `active_display` or `select_display` selected.
    /// `None` means this platform cannot repeat a region.
    fn active_geometry(&self) -> Option<DisplayGeometry> {
        None
    }
    /// Make the display with exactly this geometry the active one, returning
    /// its capture index. `None` when it is gone or was rearranged or rescaled.
    fn select_display(&self, _target: DisplayGeometry) -> Option<u32> {
        None
    }
    /// Enumerate all attached displays in virtual desktop coordinates.
    /// Returning an empty list falls back to legacy single-display capture
    /// (used by minimal test stubs).
    fn list_displays(&self) -> Result<Vec<DisplayDescriptor>, String> {
        let active = self.active_display()?;
        let scale = self.active_scale();
        if let Some(geom) = self.active_geometry() {
            Ok(vec![DisplayDescriptor {
                id: active.to_string(),
                index: active as usize,
                virtual_rect: LogicalRect {
                    left: geom.x as f64 / scale.max(1e-6),
                    top: geom.y as f64 / scale.max(1e-6),
                    width: geom.width as f64 / scale.max(1e-6),
                    height: geom.height as f64 / scale.max(1e-6),
                },
                pixel_width: geom.width,
                pixel_height: geom.height,
                scale,
                css_per_virtual: 1.0,
                pixels_per_virtual: scale,
                is_primary: true,
            }])
        } else {
            Ok(Vec::new())
        }
    }
    /// Global cursor position in virtual desktop coordinates.
    fn cursor_virtual_point(&self) -> Option<(f64, f64)> {
        None
    }
    /// Capture all enumerated displays concurrently to the corresponding `outs`.
    fn capture_displays(
        &self,
        displays: &[DisplayDescriptor],
        outs: &[PathBuf],
    ) -> Result<(), String> {
        if displays.len() != outs.len() {
            return Err("display/output path count mismatch".to_string());
        }
        for (d, out) in displays.iter().zip(outs.iter()) {
            let disp = d.id.parse::<u32>().unwrap_or(d.index as u32);
            self.capture_display(disp, out)?;
        }
        Ok(())
    }
}

/// Restrict a freshly-written capture file to owner-only access
/// (best-effort: a chmod failure must never fail the capture itself).
#[cfg(unix)]
pub(crate) fn restrict_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
pub(crate) fn restrict_permissions(_path: &Path) {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    Busy,
    CapturedAlready,
    Io(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaptureError::Busy => write!(f, "a capture is already in progress"),
            CaptureError::CapturedAlready => write!(f, "no capture in progress to finish"),
            CaptureError::Io(e) => write!(f, "capture failed: {e}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureResult {
    Ok,
    Err(CaptureError),
}

pub struct CaptureHandle;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CaptureSession {
    pub path: PathBuf,
    pub rect: LogicalRect,
    pub scale: f64,
}

/// The latest committed selection. Kept in memory only, so it never outlives
/// the app and a region of the screen is never written to disk.
#[derive(Debug, Clone, PartialEq)]
pub struct LastRegion {
    pub rect: LogicalRect,
    pub displays: Vec<DisplayGeometry>,
}

#[derive(Debug, Clone)]
pub struct LiveCaptureSession {
    pub session_id: String,
    pub captures: Vec<CapturedDisplay>,
    pub cursor_display_index: usize,
    pub single_display_stub: bool,
}

static SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
struct PreviewState {
    source: Option<String>,
    current: Option<PathBuf>,
    active_drags: HashMap<PathBuf, usize>,
}

/// Keeps a preview file alive for the lifetime of one native file drag.
pub struct PreviewDragLease {
    path: PathBuf,
    state: Arc<Mutex<PreviewState>>,
}

impl PreviewDragLease {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PreviewDragLease {
    fn drop(&mut self) {
        let remove_file = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(count) = state.active_drags.get_mut(&self.path) {
                if *count > 1 {
                    *count -= 1;
                } else {
                    state.active_drags.remove(&self.path);
                }
            }
            state.current.as_deref() != Some(self.path.as_path())
                && !state.active_drags.contains_key(&self.path)
        };
        if remove_file {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub struct CaptureOrchestrator {
    provider: Arc<dyn ScreenProvider>,
    busy: AtomicBool,
    /// Exclusive claim for `finish` so two concurrent croppers cannot both
    /// run. Unlike `busy`, this is released on crop Io so overlay retry can
    /// call `finish` again while the session stays busy.
    finishing: AtomicBool,
    /// Claim shared by the window-facing capture actions. The overlay can be
    /// hidden while commit is working, so visibility alone cannot serialize
    /// triggers with commit, cancel, or reopening a saved capture.
    entering: AtomicBool,
    last: Mutex<Option<(PathBuf, LogicalRect, f64)>>,
    screen: Mutex<Option<PixelRect>>,
    live_session: Mutex<Option<LiveCaptureSession>>,
    /// Copy of the image the editor is showing. `start` and `cancel` delete
    /// `last` only, so a new capture cannot remove or replace an open edit.
    editor_pin: Mutex<Option<(PathBuf, LogicalRect, f64)>>,
    /// Editor window was visible and has been hidden for an in-flight capture.
    editor_suspended: AtomicBool,
    source: Mutex<Option<String>>,
    editor_source: Mutex<Option<String>>,
    exclusions: Mutex<crate::tools::Exclusions>,
    last_region: Mutex<Option<LastRegion>>,
    target_display: Mutex<Option<DisplayGeometry>>,
    mounted_overlays: Mutex<HashSet<String>>,
    mount_cv: Condvar,
    /// Copy of the latest result for the floating thumbnail. The capture it
    /// came from is deleted by the next `start`, and a drop target may still
    /// be reading this one.
    preview: Arc<Mutex<PreviewState>>,
}

impl CaptureOrchestrator {
    pub fn new(provider: impl ScreenProvider + 'static) -> Self {
        CaptureOrchestrator {
            provider: Arc::new(provider),
            busy: AtomicBool::new(false),
            finishing: AtomicBool::new(false),
            entering: AtomicBool::new(false),
            last: Mutex::new(None),
            screen: Mutex::new(None),
            live_session: Mutex::new(None),
            editor_pin: Mutex::new(None),
            editor_suspended: AtomicBool::new(false),
            source: Mutex::default(),
            editor_source: Mutex::default(),
            exclusions: Mutex::default(),
            last_region: Mutex::new(None),
            target_display: Mutex::new(None),
            mounted_overlays: Mutex::new(HashSet::new()),
            mount_cv: Condvar::new(),
            preview: Arc::new(Mutex::new(PreviewState::default())),
        }
    }

    /// Try to become the single holder of the capture-trigger entry claim.
    /// Returns `true` exactly when no other trigger is being processed.
    fn try_claim_trigger(&self) -> bool {
        !self.entering.swap(true, Ordering::SeqCst)
    }

    /// Release the capture-trigger entry claim (also done by
    /// [`TriggerClaimGuard`] on drop).
    fn release_trigger(&self) {
        self.entering.store(false, Ordering::SeqCst);
    }

    fn lock_last(&self) -> std::sync::MutexGuard<'_, Option<(PathBuf, LogicalRect, f64)>> {
        self.last.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_screen(&self) -> std::sync::MutexGuard<'_, Option<PixelRect>> {
        self.screen.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_live(&self) -> std::sync::MutexGuard<'_, Option<LiveCaptureSession>> {
        self.live_session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_pin(&self) -> std::sync::MutexGuard<'_, Option<(PathBuf, LogicalRect, f64)>> {
        self.editor_pin.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn active_scale(&self) -> f64 {
        if let Some(live) = self.lock_live().as_ref() {
            if let Some(cap) = live.captures.get(live.cursor_display_index) {
                return cap.descriptor.scale;
            }
        }
        self.provider.active_scale()
    }

    pub fn last_region(&self) -> Option<LastRegion> {
        self.last_region
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn target_display(&self) -> Option<DisplayGeometry> {
        *self
            .target_display
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn mark_overlay_mounted(&self, label: &str) {
        let mut mounted = self
            .mounted_overlays
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        mounted.insert(label.to_string());
        self.mount_cv.notify_all();
    }

    pub fn wait_for_overlays_mounted(&self, labels: &[String], timeout: Duration) {
        if labels.is_empty() {
            return;
        }
        let deadline = Instant::now() + timeout;
        let mut mounted = self
            .mounted_overlays
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        while !labels.iter().all(|l| mounted.contains(l)) {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, wait_res) = self
                .mount_cv
                .wait_timeout(mounted, remaining)
                .unwrap_or_else(|e| e.into_inner());
            mounted = guard;
            if wait_res.timed_out() {
                break;
            }
        }
    }

    pub fn live_session(&self) -> Option<LiveCaptureSession> {
        self.lock_live().clone()
    }

    pub fn active_geometry(&self) -> Option<DisplayGeometry> {
        if let Some(target) = self.target_display() {
            return Some(target);
        }
        self.provider.active_geometry()
    }

    pub fn preview(&self) -> Option<PathBuf> {
        self.preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .clone()
    }

    pub fn preview_matches(&self, expected: &Path) -> bool {
        self.preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .as_deref()
            == Some(expected)
    }

    /// Acquire a lease only when `expected` names the current backend-issued preview.
    pub fn begin_preview_drag(&self, expected: &str) -> Option<PreviewDragLease> {
        let path = PathBuf::from(expected);
        {
            let mut state = self.preview.lock().unwrap_or_else(|e| e.into_inner());
            if state.current.as_deref() != Some(path.as_path()) {
                return None;
            }
            *state.active_drags.entry(path.clone()).or_insert(0) += 1;
        }
        Some(PreviewDragLease {
            path,
            state: Arc::clone(&self.preview),
        })
    }

    /// Keep `bytes` as the thumbnail image, replacing the previous one. It is
    /// named like a saved capture because a drag hands this file to other apps.
    pub fn preview_source(&self, path: &Path) -> Option<String> {
        let state = self.preview.lock().unwrap_or_else(|e| e.into_inner());
        if state.current.as_deref() == Some(path) { state.source.clone() } else { None }
    }

    pub fn keep_preview(&self, bytes: &[u8], source: Option<String>) -> Result<(), String> {
        let dir = preview_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = crate::core::output::save_image(
            &dir,
            &crate::domain::naming::default_filename(),
            bytes,
        )
        .map_err(|e| e.to_string())?;
        restrict_permissions(&path);
        let old = {
            let mut state = self.preview.lock().unwrap_or_else(|e| e.into_inner());
            state.source = source;
            let old = state.current.replace(path);
            old.filter(|path| !state.active_drags.contains_key(path))
        };
        if let Some(old) = old {
            let _ = std::fs::remove_file(old);
        }
        Ok(())
    }

    pub fn clear_preview(&self) {
        let old = {
            let mut state = self.preview.lock().unwrap_or_else(|e| e.into_inner());
            let old = state.current.take();
            old.filter(|path| !state.active_drags.contains_key(path))
        };
        if let Some(old) = old {
            let _ = std::fs::remove_file(old);
        }
    }

    /// Clear the current preview only when it still matches the supplied identity.
    pub fn clear_preview_if(&self, expected: &str) -> bool {
        let old = {
            let mut state = self.preview.lock().unwrap_or_else(|e| e.into_inner());
            if state.current.as_deref() != Some(Path::new(expected)) {
                return false;
            }
            let old = state.current.take();
            old.filter(|path| !state.active_drags.contains_key(path))
        };
        if let Some(old) = old {
            let _ = std::fs::remove_file(old);
        }
        true
    }

    pub fn start(&self) -> Result<CaptureHandle, CaptureError> {
        self.start_on(None)
    }

    fn cleanup_live_session_files(&self) {
        if let Some(live) = self.lock_live().take() {
            for cap in live.captures {
                let _ = std::fs::remove_file(&cap.image_path);
            }
        }
    }

    /// Capture all attached displays (or the single active display for minimal
    /// test stubs). When `target` is `Some`, it biases the default cursor
    /// display if that display is still attached.
    pub fn start_on(&self, target: Option<DisplayGeometry>) -> Result<CaptureHandle, CaptureError> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(CaptureError::Busy);
        }
        let old = self.lock_last().take();
        if let Some((path, _, _)) = old {
            let _ = std::fs::remove_file(&path);
        }
        self.cleanup_live_session_files();

        if let Some(target) = target {
            let _ = self.provider.select_display(target);
        }

        let displays = match self.provider.list_displays() {
            Ok(d) => d,
            Err(e) => {
                self.busy.store(false, Ordering::SeqCst);
                return Err(CaptureError::Io(e));
            }
        };

        if !displays.is_empty() {
            let paths: Vec<PathBuf> = (0..displays.len())
                .map(|i| temp_capture_path(&format!("full-{i}")))
                .collect();
            if let Err(e) = self.provider.capture_displays(&displays, &paths) {
                for p in &paths {
                    let _ = std::fs::remove_file(p);
                }
                self.busy.store(false, Ordering::SeqCst);
                return Err(CaptureError::Io(e));
            }

            let cursor_display_index = if let Some(t) = target {
                displays
                    .iter()
                    .position(|d| d.to_display_geometry() == t)
                    .unwrap_or(0)
            } else if let Some((cx, cy)) = self.provider.cursor_virtual_point() {
                VirtualDesktop::new(displays.clone())
                    .display_containing_point(cx, cy)
                    .map(|d| d.index)
                    .unwrap_or(0)
            } else if let Some(geom) = self.provider.active_geometry() {
                displays
                    .iter()
                    .position(|d| d.to_display_geometry() == geom)
                    .unwrap_or(0)
            } else {
                0
            }
            .min(displays.len().saturating_sub(1));

            let captures: Vec<CapturedDisplay> = displays
                .into_iter()
                .zip(paths)
                .map(|(descriptor, image_path)| CapturedDisplay {
                    descriptor,
                    image_path,
                })
                .collect();

            let primary_cap = &captures[cursor_display_index];
            let primary_scale = primary_cap.descriptor.scale;
            *self.target_display.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(primary_cap.descriptor.to_display_geometry());
            *self.lock_screen() = Some(PixelRect {
                left: 0,
                top: 0,
                width: primary_cap.descriptor.pixel_width,
                height: primary_cap.descriptor.pixel_height,
            });
            *self.lock_last() = Some((
                primary_cap.image_path.clone(),
                LogicalRect {
                    left: 0.0,
                    top: 0.0,
                    width: 0.0,
                    height: 0.0,
                },
                primary_scale,
            ));
            let session_id = format!("cap-{}", SESSION_SEQ.fetch_add(1, Ordering::Relaxed));
            *self.lock_live() = Some(LiveCaptureSession {
                session_id,
                captures,
                cursor_display_index,
                single_display_stub: false,
            });
            return Ok(CaptureHandle);
        }

        // Single-display fallback path for minimal test stubs (`StubProvider`).
        let path = temp_capture_path("full");
        let selected = target.and_then(|target| self.provider.select_display(target));
        let display = match selected.map_or_else(|| self.provider.active_display(), Ok) {
            Ok(display) => display,
            Err(e) => {
                self.busy.store(false, Ordering::SeqCst);
                return Err(CaptureError::Io(e));
            }
        };
        match self.provider.capture_display(display, &path) {
            Ok(()) => {
                let png_header_started = Instant::now();
                let (w, h) = png_dimensions(&path).unwrap_or((1, 1));
                if cfg!(debug_assertions) {
                    eprintln!(
                        "[eisen:timing] png header: {}ms",
                        png_header_started.elapsed().as_millis()
                    );
                }
                let descriptor = DisplayDescriptor {
                    id: display.to_string(),
                    index: 0,
                    virtual_rect: LogicalRect {
                        left: 0.0,
                        top: 0.0,
                        width: w as f64,
                        height: h as f64,
                    },
                    pixel_width: w,
                    pixel_height: h,
                    scale: 1.0,
                    css_per_virtual: 1.0,
                    pixels_per_virtual: 1.0,
                    is_primary: true,
                };
                *self.lock_screen() = Some(PixelRect {
                    left: 0,
                    top: 0,
                    width: w,
                    height: h,
                });
                *self.lock_last() = Some((
                    path.clone(),
                    LogicalRect {
                        left: 0.0,
                        top: 0.0,
                        width: 0.0,
                        height: 0.0,
                    },
                    1.0,
                ));
                let session_id = format!("cap-{}", SESSION_SEQ.fetch_add(1, Ordering::Relaxed));
                *self.lock_live() = Some(LiveCaptureSession {
                    session_id,
                    captures: vec![CapturedDisplay {
                        descriptor,
                        image_path: path,
                    }],
                    cursor_display_index: 0,
                    single_display_stub: true,
                });
                Ok(CaptureHandle)
            }
            Err(e) => {
                self.busy.store(false, Ordering::SeqCst);
                let _ = std::fs::remove_file(&path);
                Err(CaptureError::Io(e))
            }
        }
    }

    pub fn finish(&self, rect: LogicalRect) -> Result<CaptureSession, CaptureError> {
        self.finish_anchored(rect, None, None)
    }

    pub fn finish_anchored(
        &self,
        rect: LogicalRect,
        anchor_display_id: Option<&str>,
        expected_session_id: Option<&str>,
    ) -> Result<CaptureSession, CaptureError> {
        // Claim single-flight crop ownership without clearing `busy`. Losers
        // (and callers with no live session) get CapturedAlready; overlay
        // retry after crop Io can CAS again because we release `finishing`
        // on Io while leaving `busy` set.
        if self
            .finishing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(CaptureError::CapturedAlready);
        }
        if !self.is_busy() {
            self.finishing.store(false, Ordering::SeqCst);
            return Err(CaptureError::CapturedAlready);
        }
        let Some(live) = self.lock_live().clone() else {
            self.finishing.store(false, Ordering::SeqCst);
            self.busy.store(false, Ordering::SeqCst);
            return Err(CaptureError::CapturedAlready);
        };
        if let Some(expected_sid) = expected_session_id {
            if expected_sid != live.session_id {
                self.finishing.store(false, Ordering::SeqCst);
                return Err(CaptureError::CapturedAlready);
            }
        }

        let effective_rect = if live.captures.len() == 1 {
            rect.clamp_to(live.captures[0].descriptor.virtual_rect)
        } else {
            rect
        };
        if let Some(source)=self.exclusions.lock().unwrap_or_else(|e|e.into_inner()).blocked_source(effective_rect) {
            self.set_source(Some(source));
        }
        let out = temp_capture_path("region");

        let crop_started = Instant::now();
        let composite =
            match compositor::composite_region(&live.captures, effective_rect, anchor_display_id, &out) {
                Ok(comp) => comp,
                Err(e) => {
                    self.finishing.store(false, Ordering::SeqCst);
                    let _ = std::fs::remove_file(&out);
                    return Err(CaptureError::Io(e));
                }
            };
        if cfg!(debug_assertions) {
            eprintln!(
                "[eisen:timing] composite_region: {}ms",
                crop_started.elapsed().as_millis()
            );
        }

        let descriptors: Vec<DisplayDescriptor> = live
            .captures
            .iter()
            .map(|c| c.descriptor.clone())
            .collect();
        let desktop = VirtualDesktop::new(descriptors);
        let anchor_desc = desktop.resolve_anchor_display(
            anchor_display_id,
            effective_rect,
            live.cursor_display_index,
        );
        if let Some(anchor_geom) = anchor_desc.map(|d| d.to_display_geometry()) {
            *self.target_display.lock().unwrap_or_else(|e| e.into_inner()) = Some(anchor_geom);
        }

        let intersected_geoms: Vec<DisplayGeometry> = desktop
            .intersected_displays(effective_rect)
            .into_iter()
            .map(|d| d.to_display_geometry())
            .collect();
        if (!live.single_display_stub || self.provider.active_geometry().is_some())
            && !intersected_geoms.is_empty()
        {
            *self.last_region.lock().unwrap_or_else(|e| e.into_inner()) = Some(LastRegion {
                rect: effective_rect,
                displays: intersected_geoms,
            });
        }

        let editor_scale = composite.output_ppv.max(composite.anchor_scale).max(1e-6);
        let session_rect = if live.captures.len() == 1
            && (live.captures[0].descriptor.css_per_virtual - 1.0).abs() < 1e-6
        {
            composite.rect
        } else {
            LogicalRect {
                left: 0.0,
                top: 0.0,
                width: (composite.pixel_width as f64 / editor_scale).max(1.0),
                height: (composite.pixel_height as f64 / editor_scale).max(1.0),
            }
        };

        self.cleanup_live_session_files();
        let old = self
            .lock_last()
            .replace((out.clone(), session_rect, editor_scale));
        if let Some((path, _, _)) = old {
            let _ = std::fs::remove_file(&path);
        }
        self.busy.store(false, Ordering::SeqCst);
        self.finishing.store(false, Ordering::SeqCst);
        Ok(CaptureSession {
            path: out,
            rect: session_rect,
            scale: editor_scale,
        })
    }

    pub fn cancel(&self) {
        self.finishing.store(false, Ordering::SeqCst);
        self.busy.store(false, Ordering::SeqCst);
        self.cleanup_live_session_files();
        let old = self.lock_last().take();
        if let Some((path, _, _)) = old {
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Copy the live capture to a file `start` and `cancel` will not delete.
    pub fn source_app(&self, editor: bool) -> Option<String> {
        let source = if editor { &self.editor_source } else { &self.source };
        source.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_source(&self, source: Option<String>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = source;
    }

    pub fn pin_from_last(&self) -> Result<(), String> {
        let Some((src, rect, scale)) = self.last() else {
            return Err("no capture session; commit a region first".to_string());
        };
        if !src.is_file() {
            return Err(format!("capture file no longer exists: {}", src.display()));
        }
        let out = temp_capture_path("editor");
        std::fs::copy(&src, &out).map_err(|e| format!("failed to pin editor capture: {e}"))?;
        restrict_permissions(&out);
        *self.editor_source.lock().unwrap_or_else(|e| e.into_inner()) = self.source_app(false);
        let old = self.lock_pin().replace((out, rect, scale));
        if let Some((path, _, _)) = old {
            if path != src {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }

    pub fn editor_pin(&self) -> Option<(PathBuf, LogicalRect, f64)> {
        self.lock_pin().clone()
    }

    /// Drop the editor's private copy. Called when the editor window closes.
    pub fn clear_editor_pin(&self) {
        self.editor_suspended.store(false, Ordering::SeqCst);
        if let Some((path, _, _)) = self.lock_pin().take() {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn mark_editor_suspended(&self) {
        self.editor_suspended.store(true, Ordering::SeqCst);
    }

    pub fn clear_editor_suspended(&self) {
        self.editor_suspended.store(false, Ordering::SeqCst);
    }

    /// Show the editor again if this capture hid it. Returns whether it was hidden.
    pub fn take_editor_suspended(&self) -> bool {
        self.editor_suspended.swap(false, Ordering::SeqCst)
    }

    /// Record the display scale factor for converting logical rects to pixels.
    pub fn set_scale(&self, scale: f64) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        if let Some((_, _, s)) = self.lock_last().as_mut() {
            *s = scale;
        }
        if let Some(live) = self.lock_live().as_mut() {
            if live.single_display_stub {
                if let Some(cap) = live.captures.first_mut() {
                    cap.descriptor.scale = scale;
                    cap.descriptor.pixels_per_virtual = scale;
                    cap.descriptor.virtual_rect.width = cap.descriptor.pixel_width as f64 / scale;
                    cap.descriptor.virtual_rect.height = cap.descriptor.pixel_height as f64 / scale;
                }
            }
        }
    }

    pub fn last(&self) -> Option<(PathBuf, LogicalRect, f64)> {
        self.lock_last().clone()
    }

    pub(crate) fn require_capture_path(&self, expected: &str) -> Result<(), String> {
        if let Some(live) = self.lock_live().as_ref() {
            if live.captures.iter().any(|c| c.image_path.as_os_str() == expected) {
                return Ok(());
            }
        }
        if !self
            .lock_last()
            .as_ref()
            .is_some_and(|(path, _, _)| path.as_os_str() == expected)
        {
            return Err("the capture changed; select a region again".to_string());
        }
        Ok(())
    }

    /// Resolve only the current committed capture. A renderer can identify an
    /// expected result without granting access to any other path.
    pub(crate) fn committed_path(&self, expected: Option<&str>) -> Result<PathBuf, String> {
        if self.is_busy() {
            return Err("finish selecting a capture first".to_string());
        }
        let (path, _, _) = self
            .last()
            .ok_or_else(|| "no committed capture".to_string())?;
        if expected.is_some_and(|expected| path.as_os_str() != expected) {
            return Err("the capture changed; select a region again".to_string());
        }
        Ok(path)
    }

    /// Reopen an existing image (e.g. from the session history) as the current
    /// session. The source is copied to a fresh temp file so the
    /// orchestrator's temp-file lifecycle (deleted on the next `start` or
    /// `cancel`) never touches the user's original file. The region is set
    /// from the image's pixel dimensions at scale 1.0 so the editor canvas
    /// sizes correctly.
    pub fn reopen(&self, src: &Path) -> Result<(), String> {
        if !src.is_file() {
            return Err(format!("capture file no longer exists: {}", src.display()));
        }
        if self.is_busy() {
            return Err(
                "a capture is in progress; finish or cancel it before reopening".to_string(),
            );
        }
        let out = temp_capture_path("reopen");
        // `fs::copy` replicates the SOURCE mode, so a world-readable saved
        // capture would otherwise reintroduce 0644 into $TMPDIR.
        std::fs::copy(src, &out).map_err(|e| format!("failed to copy capture: {e}"))?;
        restrict_permissions(&out);
        let (w, h) = png_dimensions(&out).unwrap_or((1, 1));
        self.set_source(None);
        self.busy.store(false, Ordering::SeqCst);
        let old = self.lock_last().replace((
            out.clone(),
            LogicalRect {
                left: 0.0,
                top: 0.0,
                width: w as f64,
                height: h as f64,
            },
            1.0,
        ));
        if let Some((path, _, _)) = old {
            let _ = std::fs::remove_file(&path);
        }
        Ok(())
    }
}

/// RAII token holding the capture-trigger entry claim. Releasing on drop
/// guarantees the claim is freed on every early-return path.
pub(crate) struct TriggerClaimGuard<'a> {
    orchestrator: &'a CaptureOrchestrator,
}

impl<'a> TriggerClaimGuard<'a> {
    pub(crate) fn acquire(orchestrator: &'a CaptureOrchestrator) -> Option<Self> {
        if orchestrator.try_claim_trigger() {
            Some(TriggerClaimGuard { orchestrator })
        } else {
            None
        }
    }
}

impl Drop for TriggerClaimGuard<'_> {
    fn drop(&mut self) {
        self.orchestrator.release_trigger();
    }
}

/// Overlay window label for 0-based display index `index`.
pub(crate) fn overlay_label(index: usize) -> String {
    format!("overlay-{index}")
}

/// Return all existing overlay windows (`overlay-*` and legacy `overlay`), sorted stably.
pub(crate) fn all_overlay_windows(app: &tauri::AppHandle) -> Vec<tauri::WebviewWindow> {
    use tauri::Manager;
    let mut windows: Vec<(usize, String, tauri::WebviewWindow)> = app
        .webview_windows()
        .into_iter()
        .filter_map(|(label, win)| {
            if label == "overlay" {
                Some((0usize, label, win))
            } else if let Some(rest) = label.strip_prefix("overlay-") {
                let idx = rest.parse::<usize>().unwrap_or(usize::MAX);
                Some((idx, label, win))
            } else {
                None
            }
        })
        .collect();
    windows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    windows.into_iter().map(|(_, _, win)| win).collect()
}

pub(crate) fn hide_all_overlays(app: &tauri::AppHandle) {
    for win in all_overlay_windows(app) {
        let _ = win.hide();
    }
}

pub(crate) fn show_active_overlays(app: &tauri::AppHandle, count: usize) {
    for win in all_overlay_windows(app).into_iter().take(count.max(1)) {
        let _ = win.show();
    }
}

pub(crate) fn build_overlay_window<M: tauri::Manager<tauri::Wry>>(
    manager: &M,
    label: &str,
) -> tauri::Result<tauri::WebviewWindow> {
    let builder = tauri::WebviewWindowBuilder::new(
        manager,
        label,
        tauri::WebviewUrl::App("overlay".into()),
    )
    .title("EiSen Overlay")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .visible(false);
    #[cfg(target_os = "macos")]
    let builder = builder.accept_first_mouse(true);
    builder.build()
}

fn ensure_overlay_pool(
    app: &tauri::AppHandle,
    count: usize,
    orchestrator: &CaptureOrchestrator,
) -> Result<Vec<tauri::WebviewWindow>, String> {
    use tauri::Manager;
    let mut overlays = Vec::with_capacity(count);
    let mut newly_created = Vec::new();
    for i in 0..count {
        let label = overlay_label(i);
        if let Some(existing) = app.get_webview_window(&label) {
            overlays.push(existing);
        } else {
            let created = build_overlay_window(app, &label)
                .map_err(|e| format!("failed to build overlay window {label}: {e}"))?;
            newly_created.push(label);
            overlays.push(created);
        }
    }
    if !newly_created.is_empty() {
        orchestrator.wait_for_overlays_mounted(&newly_created, Duration::from_millis(2000));
    }
    Ok(overlays)
}

/// Convert an overlay presentation failure into a contextual error while
/// releasing the captured session.
fn overlay_presentation_failure(
    orchestrator: &CaptureOrchestrator,
    app: Option<&tauri::AppHandle>,
    operation: &str,
    error: impl std::fmt::Display,
) -> String {
    if let Some(app) = app {
        hide_all_overlays(app);
    }
    orchestrator.cancel();
    format!("overlay {operation} failed: {error}")
}

/// Apply one overlay operation and clean up the capture if it fails.
fn check_overlay_presentation(
    orchestrator: &CaptureOrchestrator,
    app: Option<&tauri::AppHandle>,
    operation: &str,
    result: Result<(), String>,
) -> Result<(), String> {
    result.map_err(|error| overlay_presentation_failure(orchestrator, app, operation, error))
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OverlayDisplayInfo {
    pub id: String,
    pub index: usize,
    pub virtual_rect: LogicalRect,
    pub scale: f64,
    pub css_per_virtual: f64,
    pub pixels_per_virtual: f64,
    pub is_primary: bool,
}

impl From<&DisplayDescriptor> for OverlayDisplayInfo {
    fn from(d: &DisplayDescriptor) -> Self {
        OverlayDisplayInfo {
            id: d.id.clone(),
            index: d.index,
            virtual_rect: d.virtual_rect,
            scale: d.scale,
            css_per_virtual: d.css_per_virtual,
            pixels_per_virtual: d.pixels_per_virtual,
            is_primary: d.is_primary,
        }
    }
}

/// Payload for the overlay `capture-ready` event.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CaptureReady {
    pub target_label: String,
    pub session_id: String,
    pub display_index: usize,
    pub display: OverlayDisplayInfo,
    pub all_displays: Vec<OverlayDisplayInfo>,
    pub path: String,
    pub scale: f64,
    pub is_cursor_display: bool,
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectionReadyPayload {
    session_id: String,
    rect: LogicalRect,
    anchor_display_index: usize,
}

/// Hide a visible editor before the grab so its window is not in the shot.
pub(crate) fn hide_editor_for_capture(app: &tauri::AppHandle, orchestrator: &CaptureOrchestrator) {
    use tauri::Manager;
    if let Some(editor) = app.get_webview_window("editor") {
        if editor.is_visible().unwrap_or(false) {
            let _ = editor.hide();
            orchestrator.mark_editor_suspended();
        }
    }
}

/// Bring the editor back after a capture that hid it ends without replacing it.
pub(crate) fn restore_editor_after_capture(
    app: &tauri::AppHandle,
    orchestrator: &CaptureOrchestrator,
) {
    use tauri::Manager;
    if orchestrator.take_editor_suspended() {
        if let Some(editor) = app.get_webview_window("editor") {
            let _ = editor.show();
        }
    }
}

/// Restores a suspended editor when a capture start fails. Disarm on success
/// so the editor stays hidden until the overlay session ends.
struct EditorHold {
    app: tauri::AppHandle,
    orchestrator: Arc<CaptureOrchestrator>,
    release_on_drop: bool,
}

impl Drop for EditorHold {
    fn drop(&mut self) {
        if self.release_on_drop {
            restore_editor_after_capture(&self.app, &self.orchestrator);
        }
    }
}

/// Begin a capture session: captures all attached displays to temp PNGs,
/// opens per-monitor overlay windows (`overlay-0..N-1`) and emits
/// `capture-ready` to each window with the unified virtual desktop layout.
pub fn begin_capture(app: &tauri::AppHandle) -> Result<String, String> {
    begin_capture_on(app, None)
}

fn begin_capture_on(
    app: &tauri::AppHandle,
    target: Option<DisplayGeometry>,
) -> Result<String, String> {
    use tauri::{Emitter, Manager};
    let orchestrator = app.state::<Arc<CaptureOrchestrator>>();
    // Serialize entry: trigger sites may run concurrently on worker threads,
    // so a second trigger must short-circuit instead of racing through the
    // stale-busy recovery branch against another task's in-flight `start()`.
    let Some(_claim) = TriggerClaimGuard::acquire(&orchestrator) else {
        return Err("a capture trigger is already being processed".to_string());
    };
    if app.get_webview_window("scroll").is_some() {
        return Err("Finish scrolling capture first".into());
    }
    let existing_overlays = all_overlay_windows(app);
    if orchestrator.is_busy() {
        if existing_overlays
            .iter()
            .any(|ov| ov.is_visible().unwrap_or(false))
        {
            // An overlay is open, so another trigger means "never mind". Its
            // own cancel path resets the selection and restores focus.
            let source = orchestrator.last().map(|(path, _, _)| path);
            for ov in &existing_overlays {
                let _ = ov.emit_to(
                    tauri::EventTarget::webview_window(ov.label()),
                    "capture-cancel",
                    &source,
                );
            }
            return Err("cancelled the open capture".to_string());
        }
        orchestrator.cancel();
    }
    #[cfg(target_os = "macos")]
    if !crate::platform::mac_adapter::has_screen_permission() {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            super::tray::show_main_window(&handle);
            if let Some(main) = handle.get_webview_window("main") {
                let _ = main.emit("show-history", ());
            }
        });
        return Err("screen recording permission required".to_string());
    }
    #[cfg(target_os = "macos")]
    crate::platform::mac_adapter::remember_previous_app();
    orchestrator.set_source(crate::tools::frontmost_app());
    *orchestrator.exclusions.lock().unwrap_or_else(|e|e.into_inner())=crate::tools::Exclusions::snapshot(app);
    hide_editor_for_capture(app, &orchestrator);
    // A confirmation still on screen must not land in the new capture.
    if let Some(feedback) = app.get_webview_window("feedback") {
        let _ = feedback.hide();
    }
    orchestrator.clear_preview();
    let mut editor_hold = EditorHold {
        app: app.clone(),
        orchestrator: (*orchestrator).clone(),
        release_on_drop: true,
    };
    let hide_started = Instant::now();
    hide_all_overlays(app);
    if cfg!(debug_assertions) {
        eprintln!(
            "[eisen:timing] overlay hide: {}ms",
            hide_started.elapsed().as_millis()
        );
    }
    let start_started = Instant::now();
    orchestrator.start_on(target).map_err(|e| e.to_string())?;
    if cfg!(debug_assertions) {
        eprintln!(
            "[eisen:timing] orchestrator.start: {}ms",
            start_started.elapsed().as_millis()
        );
    }

    let live = orchestrator.live_session().ok_or_else(|| {
        overlay_presentation_failure(
            &orchestrator,
            Some(app),
            "session lookup",
            "capture did not produce a live session",
        )
    })?;
    let overlays = ensure_overlay_pool(app, live.captures.len(), &orchestrator)
        .map_err(|e| overlay_presentation_failure(&orchestrator, Some(app), "pool", e))?;

    #[cfg(target_os = "macos")]
    {
        let primary_height = crate::platform::mac_adapter::last_primary_height();
        let pairs: Vec<(tauri::WebviewWindow, LogicalRect)> = overlays
            .iter()
            .zip(live.captures.iter())
            .map(|(ov, cap)| (ov.clone(), cap.descriptor.virtual_rect))
            .collect();
        check_overlay_presentation(
            &orchestrator,
            Some(app),
            "elevate",
            app.run_on_main_thread(move || {
                for (ov, rect) in pairs {
                    crate::platform::mac_adapter::elevate_overlay_window_for_rect(
                        &ov,
                        rect,
                        primary_height,
                    );
                }
            })
            .map_err(|e| e.to_string()),
        )?;
    }
    #[cfg(target_os = "windows")]
    {
        for (ov, cap) in overlays.iter().zip(live.captures.iter()) {
            let rect = cap.descriptor.virtual_rect;
            let pos_x = rect.left.round() as i32;
            let pos_y = rect.top.round() as i32;
            let size_w = rect.width.round().max(1.0) as u32;
            let size_h = rect.height.round().max(1.0) as u32;
            check_overlay_presentation(
                &orchestrator,
                Some(app),
                "set_position",
                ov.set_position(tauri::PhysicalPosition::new(pos_x, pos_y))
                    .map_err(|e| e.to_string()),
            )?;
            check_overlay_presentation(
                &orchestrator,
                Some(app),
                "set_size",
                ov.set_size(tauri::PhysicalSize::new(size_w, size_h))
                    .map_err(|e| e.to_string()),
            )?;
        }
    }

    for ov in &overlays {
        check_overlay_presentation(
            &orchestrator,
            Some(app),
            "show",
            ov.show().map_err(|e| e.to_string()),
        )?;
    }
    if let Some(cursor_ov) = overlays.get(live.cursor_display_index) {
        check_overlay_presentation(
            &orchestrator,
            Some(app),
            "set_focus",
            cursor_ov.set_focus().map_err(|e| e.to_string()),
        )?;
    }

    let all_displays: Vec<OverlayDisplayInfo> = live
        .captures
        .iter()
        .map(|cap| OverlayDisplayInfo::from(&cap.descriptor))
        .collect();

    let emit_started = Instant::now();
    for (idx, (ov, cap)) in overlays.iter().zip(live.captures.iter()).enumerate() {
        let path_str = cap.image_path.to_string_lossy().to_string();
        let target_label = ov.label().to_string();
        let payload = CaptureReady {
            target_label: target_label.clone(),
            session_id: live.session_id.clone(),
            display_index: idx,
            display: all_displays[idx].clone(),
            all_displays: all_displays.clone(),
            path: path_str,
            scale: cap.descriptor.scale,
            is_cursor_display: idx == live.cursor_display_index,
        };
        check_overlay_presentation(
            &orchestrator,
            Some(app),
            "emit capture-ready",
            ov.emit_to(
                tauri::EventTarget::webview_window(&target_label),
                "capture-ready",
                payload,
            )
            .map_err(|e| e.to_string()),
        )?;
    }
    if cfg!(debug_assertions) {
        eprintln!(
            "[eisen:timing] capture-ready emit: {}ms",
            emit_started.elapsed().as_millis()
        );
    }
    let primary_path = live
        .captures
        .get(live.cursor_display_index)
        .map(|c| c.image_path.to_string_lossy().to_string())
        .unwrap_or_default();
    editor_hold.release_on_drop = false;
    Ok(primary_path)
}

/// Capture all displays and pre-select the full cursor display in the overlay pool.
pub fn begin_fullscreen_capture(app: &tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;
    let path = begin_capture(app)?;
    let orchestrator = app.state::<Arc<CaptureOrchestrator>>();
    if let Some(live) = orchestrator.live_session() {
        if let Some(cursor_cap) = live.captures.get(live.cursor_display_index) {
            emit_selection_ready(
                app,
                live.captures.len(),
                "fullscreen-ready",
                SelectionReadyPayload {
                    session_id: live.session_id,
                    rect: cursor_cap.descriptor.virtual_rect,
                    anchor_display_index: live.cursor_display_index,
                },
            )?;
        }
    }
    Ok(path)
}

/// Capture all displays and pre-select the previous region when every display
/// it intersected still matches the live layout.
pub fn begin_repeat_capture(app: &tauri::AppHandle) -> Result<String, String> {
    use tauri::Manager;

    let orchestrator = app.state::<Arc<CaptureOrchestrator>>();
    let region = orchestrator.last_region();
    let target_bias = region.as_ref().and_then(|r| r.displays.first().copied());
    let path = begin_capture_on(app, target_bias)?;
    if let (Some(region), Some(live)) = (region, orchestrator.live_session()) {
        let live_geoms: Vec<DisplayGeometry> = live
            .captures
            .iter()
            .map(|c| c.descriptor.to_display_geometry())
            .collect();
        let all_match = !region.displays.is_empty()
            && region
                .displays
                .iter()
                .all(|prev| live_geoms.iter().any(|cur| cur == prev));
        if all_match {
            let desktop = VirtualDesktop::new(
                live.captures
                    .iter()
                    .map(|c| c.descriptor.clone())
                    .collect(),
            );
            let anchor_idx = desktop
                .largest_overlap_display(region.rect)
                .map(|d| d.index)
                .unwrap_or(live.cursor_display_index);
            emit_selection_ready(
                app,
                live.captures.len(),
                "region-ready",
                SelectionReadyPayload {
                    session_id: live.session_id,
                    rect: region.rect,
                    anchor_display_index: anchor_idx,
                },
            )?;
        }
    }
    Ok(path)
}

/// Tell active overlays, which already have the images, what virtual region to pre-select.
fn emit_selection_ready<S: serde::Serialize + Clone>(
    app: &tauri::AppHandle,
    count: usize,
    event: &str,
    payload: S,
) -> Result<(), String> {
    use tauri::{Emitter, Manager};

    let orchestrator = app.state::<Arc<CaptureOrchestrator>>();
    let overlays = all_overlay_windows(app);
    if overlays.len() < count {
        restore_editor_after_capture(app, &orchestrator);
        return Err(overlay_presentation_failure(
            &orchestrator,
            Some(app),
            "window lookup",
            "overlay windows are unavailable for a pre-selected capture",
        ));
    }
    for ov in overlays.into_iter().take(count) {
        if let Err(err) = check_overlay_presentation(
            &orchestrator,
            Some(app),
            "emit selection",
            ov.emit_to(
                tauri::EventTarget::webview_window(ov.label()),
                event,
                payload.clone(),
            )
            .map_err(|e| e.to_string()),
        ) {
            restore_editor_after_capture(app, &orchestrator);
            return Err(err);
        }
    }

    Ok(())
}


pub(crate) fn temp_capture_path(kind: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    // `SystemTime` is only microsecond-granular on some platforms; the
    // monotonic suffix keeps names unique when captures race (e.g. tests).
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    crate::domain::path_guard::session_temp_dir().join(format!("eisen-{kind}-{nanos}-{seq}.png"))
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn preview_dir() -> PathBuf {
    crate::domain::path_guard::session_temp_dir().join("preview")
}

pub(crate) fn sweep_eisen_pngs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("eisen-") && name.ends_with(".png") {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

/// Sweep `$TMPDIR/eisen/` and remove leftover `eisen-*.png` files. Also
/// removes matching names in `$TMPDIR` itself so upgrades from builds that
/// wrote session PNGs next to the eisen directory do not leave leftovers.
pub fn cleanup_stale_temp_files() {
    let _ = std::fs::remove_dir_all(preview_dir());
    sweep_eisen_pngs(&crate::domain::path_guard::session_temp_dir());
    sweep_eisen_pngs(&std::env::temp_dir());
}

/// Read the pixel dimensions from a PNG header without decoding the image.
pub(crate) fn png_dimensions(path: &Path) -> Option<(u32, u32)> {
    image::ImageReader::open(path).ok()?.into_dimensions().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct StubProvider;

    impl StubProvider {
        fn new() -> Self {
            StubProvider
        }

        fn write_png(out: &Path) -> Result<(), String> {
            image::RgbaImage::new(200, 100)
                .save(out)
                .map_err(|e| e.to_string())
        }
    }

    impl ScreenProvider for StubProvider {
        fn capture_display(&self, _display: u32, out: &Path) -> Result<(), String> {
            Self::write_png(out)
        }

        fn active_display(&self) -> Result<u32, String> {
            Ok(0)
        }
    }

    #[derive(Debug)]
    struct FailingDisplayProvider;

    impl ScreenProvider for FailingDisplayProvider {
        fn capture_display(&self, _display: u32, _out: &Path) -> Result<(), String> {
            Err("capture should not start after display selection fails".to_string())
        }

        fn active_display(&self) -> Result<u32, String> {
            Err("monitor enumeration failed".to_string())
        }
    }

    fn display(x: i32) -> DisplayGeometry {
        DisplayGeometry {
            x,
            y: 0,
            width: 200,
            height: 100,
            scale: 1.0,
        }
    }

    /// Two attached displays: `active_display` picks the one under the cursor.
    struct TwoDisplayProvider {
        attached: Vec<DisplayGeometry>,
        cursor: usize,
        active: Mutex<Option<usize>>,
    }

    impl TwoDisplayProvider {
        fn new(attached: Vec<DisplayGeometry>, cursor: usize) -> Self {
            TwoDisplayProvider {
                attached,
                cursor,
                active: Mutex::new(None),
            }
        }
    }

    impl ScreenProvider for TwoDisplayProvider {
        fn capture_display(&self, _display: u32, out: &Path) -> Result<(), String> {
            StubProvider::write_png(out)
        }

        fn active_display(&self) -> Result<u32, String> {
            *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.cursor);
            Ok(self.cursor as u32)
        }

        fn active_geometry(&self) -> Option<DisplayGeometry> {
            let active = *self.active.lock().unwrap_or_else(|e| e.into_inner());
            active.map(|i| self.attached[i])
        }

        fn select_display(&self, target: DisplayGeometry) -> Option<u32> {
            let index = self.attached.iter().position(|g| *g == target)?;
            *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(index);
            Some(index as u32)
        }

        fn list_displays(&self) -> Result<Vec<DisplayDescriptor>, String> {
            Ok(self
                .attached
                .iter()
                .enumerate()
                .map(|(index, g)| DisplayDescriptor {
                    id: index.to_string(),
                    index,
                    virtual_rect: LogicalRect {
                        left: g.x as f64 / g.scale,
                        top: g.y as f64 / g.scale,
                        width: g.width as f64 / g.scale,
                        height: g.height as f64 / g.scale,
                    },
                    pixel_width: g.width,
                    pixel_height: g.height,
                    scale: g.scale,
                    css_per_virtual: 1.0,
                    pixels_per_virtual: g.scale,
                    is_primary: index == 0,
                })
                .collect())
        }

        fn cursor_virtual_point(&self) -> Option<(f64, f64)> {
            let g = self.attached.get(self.cursor)?;
            Some((
                g.x as f64 / g.scale + (g.width as f64 / g.scale) / 2.0,
                g.y as f64 / g.scale + (g.height as f64 / g.scale) / 2.0,
            ))
        }
    }

    fn region() -> LogicalRect {
        LogicalRect {
            left: 10.0,
            top: 20.0,
            width: 50.0,
            height: 40.0,
        }
    }

    #[test]
    fn preview_outlives_the_capture_it_came_from_until_cleared() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        o.start().unwrap();
        let session = o.finish(region()).unwrap();
        let bytes = std::fs::read(&session.path).unwrap();
        o.keep_preview(&bytes, Some("TestApp".into())).unwrap();
        assert_eq!(o.preview_source(&o.preview().unwrap()).as_deref(), Some("TestApp"));
        let first = o.preview().unwrap();
        assert!(o.begin_preview_drag("/tmp/not-the-current-preview.png").is_none());
        let drag_lease = o.begin_preview_drag(first.to_str().unwrap()).unwrap();
        o.start().unwrap();
        assert!(!session.path.exists(), "start deletes the previous capture");
        assert!(first.is_file(), "an active drag keeps the preview alive");

        o.keep_preview(&bytes, Some("TestApp".into())).unwrap();
        assert_eq!(o.preview_source(&o.preview().unwrap()).as_deref(), Some("TestApp"));
        let second = o.preview().unwrap();
        assert!(first.is_file(), "replacing a preview preserves an active drag file");
        assert!(!o.clear_preview_if(first.to_str().unwrap()));
        assert_eq!(o.preview(), Some(second.clone()));
        o.clear_preview();
        assert!(!second.exists());
        assert!(first.is_file(), "clearing the current preview preserves the drag file");
        drop(drag_lease);
        assert!(!first.exists(), "the drag file is removed when its lease ends");
        assert_eq!(o.preview(), None);
        o.cancel();
    }

    #[test]
    fn finish_remembers_the_region_on_the_intersected_displays() {
        let o = CaptureOrchestrator::new(TwoDisplayProvider::new(vec![display(0), display(200)], 1));
        assert_eq!(o.last_region(), None);
        o.start().unwrap();
        // Selection inside display(0)
        o.finish(region()).unwrap();
        assert_eq!(
            o.last_region(),
            Some(LastRegion {
                rect: region(),
                displays: vec![display(0)],
            })
        );

        // Selection spanning display(0) and display(200), anchored on display 1
        let spanning = LogicalRect {
            left: 180.0,
            top: 20.0,
            width: 60.0,
            height: 40.0,
        };
        o.start().unwrap();
        let session = o.finish_anchored(spanning, Some("1"), None).unwrap();
        assert_eq!(
            o.last_region(),
            Some(LastRegion {
                rect: spanning,
                displays: vec![display(0), display(200)],
            })
        );
        assert_eq!(o.target_display(), Some(display(200)));
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn a_cancelled_capture_keeps_the_previous_region_and_deletes_all_temp_files() {
        let o = CaptureOrchestrator::new(TwoDisplayProvider::new(vec![display(0), display(200)], 1));
        o.start().unwrap();
        o.finish(region()).unwrap();
        o.start().unwrap();
        let live_paths: Vec<PathBuf> = o
            .live_session()
            .unwrap()
            .captures
            .into_iter()
            .map(|c| c.image_path)
            .collect();
        assert_eq!(live_paths.len(), 2);
        assert!(live_paths.iter().all(|p| p.is_file()));
        o.cancel();
        assert!(live_paths.iter().all(|p| !p.exists()));
        assert_eq!(o.last_region().map(|r| r.rect), Some(region()));
    }

    #[test]
    fn repeat_captures_the_region_display_not_the_cursor_display() {
        let o = CaptureOrchestrator::new(TwoDisplayProvider::new(vec![display(0), display(200)], 1));
        o.start_on(Some(display(0))).unwrap();
        assert_eq!(o.target_display(), Some(display(0)));
        o.cancel();
    }

    #[test]
    fn repeat_falls_back_to_the_cursor_display_when_the_display_is_gone() {
        let o = CaptureOrchestrator::new(TwoDisplayProvider::new(vec![display(0)], 0));
        o.start_on(Some(display(200))).unwrap();
        assert_eq!(o.target_display(), Some(display(0)));
        assert_ne!(o.target_display(), Some(display(200)));
        o.cancel();
    }

    #[test]
    fn overlay_mount_handshake_wakes_once_all_labels_report() {
        let o = Arc::new(CaptureOrchestrator::new(StubProvider::new()));
        let o_bg = Arc::clone(&o);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            o_bg.mark_overlay_mounted("overlay-1");
        });
        o.wait_for_overlays_mounted(&["overlay-1".to_string()], Duration::from_millis(500));
        assert!(o
            .mounted_overlays
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains("overlay-1"));
    }

    #[test]
    fn a_provider_without_geometry_remembers_no_region() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        o.start().unwrap();
        o.finish(region()).unwrap();
        assert_eq!(o.last_region(), None);
    }

    #[test]
    fn active_display_failure_releases_busy_for_retry() {
        let o = CaptureOrchestrator::new(FailingDisplayProvider);
        let err = match o.start() {
            Ok(_) => panic!("display selection should fail"),
            Err(err) => err,
        };
        assert_eq!(err, CaptureError::Io("monitor enumeration failed".to_string()));
        assert!(!o.is_busy(), "a failed display lookup must not strand busy");
    }

    #[test]
    fn matching_monitor_uses_physical_geometry_not_list_position() {
        let target = DisplayGeometry {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
            scale: 1.25,
        };
        let monitors = vec![
            DisplayGeometry {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
            },
            target,
        ];
        assert_eq!(matching_monitor_index(target, &monitors), Some(1));
    }

    #[test]
    fn matching_monitor_returns_none_when_physical_geometry_is_missing() {
        let target = DisplayGeometry {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        };
        let monitors = vec![DisplayGeometry {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        }];
        assert_eq!(matching_monitor_index(target, &monitors), None);
    }

    #[test]
    fn single_flight() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        let r = o.start();
        assert!(r.is_ok());
        assert!(matches!(o.start(), Err(CaptureError::Busy)));
    }

    #[test]
    fn committed_path_requires_the_current_cropped_image() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        o.start().unwrap();
        assert!(o.committed_path(None).is_err());
        let first = o.finish(region()).unwrap().path;
        assert_eq!(o.committed_path(first.to_str()).unwrap(), first);

        o.start().unwrap();
        let second = o.finish(region()).unwrap().path;
        assert!(o.committed_path(first.to_str()).is_err());
        assert_eq!(o.committed_path(second.to_str()).unwrap(), second);
        o.cancel();
    }

    #[test]
    fn finish_returns_session_and_clears_busy() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        assert!(o.is_busy());
        let rect = LogicalRect {
            left: 10.0,
            top: 20.0,
            width: 30.0,
            height: 20.0,
        };
        let session = o.finish(rect).expect("finish should succeed");
        assert!(!o.is_busy());
        assert_eq!(session.rect, rect);
        assert_eq!(session.scale, 1.0);
        assert!(session.path.exists());
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn editor_pin_survives_the_next_capture() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let rect = LogicalRect {
            left: 0.0,
            top: 0.0,
            width: 40.0,
            height: 20.0,
        };
        let session = o.finish(rect).expect("finish");
        o.pin_from_last().expect("pin");
        let (pinned, pin_rect, pin_scale) = o.editor_pin().expect("pinned session");
        assert_ne!(pinned, session.path);
        assert_eq!(pin_rect, rect);
        assert_eq!(pin_scale, 1.0);
        assert!(pinned.is_file());

        assert!(o.start().is_ok());
        assert!(
            pinned.is_file(),
            "a new grab must not delete the editor pin"
        );
        assert!(!session.path.exists(), "the live capture file is replaced");
        let (live, _, _) = o.last().expect("new full capture");
        assert_ne!(live, pinned);

        o.cancel();
        assert!(pinned.is_file(), "cancel must not delete the editor pin");
        o.clear_editor_pin();
        assert!(o.editor_pin().is_none());
        assert!(!pinned.is_file());
        assert!(!live.exists());
    }

    #[test]
    fn finish_crop_io_keeps_busy_and_allows_retry() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let (full_path, _, _) = o.last().expect("full capture path");
        let backup = std::fs::read(&full_path).expect("read full capture");
        std::fs::write(&full_path, b"").expect("corrupt full capture");
        let rect = LogicalRect {
            left: 0.0,
            top: 0.0,
            width: 10.0,
            height: 10.0,
        };
        let err = o.finish(rect).expect_err("crop should fail on a non-image");
        assert!(matches!(err, CaptureError::Io(_)), "got {err:?}");
        assert!(
            o.is_busy(),
            "busy must stay true after crop Io so overlay retry can finish"
        );
        let (still, _, _) = o.last().expect("last must remain the full PNG");
        assert_eq!(still, full_path);
        assert!(full_path.exists(), "full capture must not be deleted on crop Io");
        std::fs::write(&full_path, backup).expect("restore full capture");
        let session = o.finish(rect).expect("retry finish should succeed");
        assert!(!o.is_busy());
        assert!(session.path.exists());
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn concurrent_finish_single_flight() {
        let o = std::sync::Arc::new(CaptureOrchestrator::new(StubProvider::new()));
        assert!(o.start().is_ok());
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let o = std::sync::Arc::clone(&o);
                std::thread::spawn(move || {
                    o.finish(LogicalRect {
                        left: 0.0,
                        top: 0.0,
                        width: 10.0,
                        height: 10.0,
                    })
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().expect("no panic")).collect();
        let oks: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
        assert_eq!(
            oks.len(),
            1,
            "exactly one concurrent finisher may win"
        );
        assert!(
            results
                .iter()
                .filter(|r| matches!(r, Err(CaptureError::CapturedAlready)))
                .count()
                == 1
        );
        assert!(oks[0].path.exists(), "the winning session file must survive");
        assert!(!o.is_busy());
        let _ = std::fs::remove_file(&oks[0].path);
    }

    #[test]
    fn concurrent_trigger_claims_single_flight() {
        let o = std::sync::Arc::new(CaptureOrchestrator::new(StubProvider::new()));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let o = std::sync::Arc::clone(&o);
                std::thread::spawn(move || o.try_claim_trigger())
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().expect("no panic")).collect();
        assert_eq!(
            results.iter().filter(|won| **won).count(),
            1,
            "exactly one concurrent trigger may win the entry claim"
        );
        // The claim must not leak into capture state...
        assert!(!o.is_busy());
        assert!(o.last().is_none());
        // ...and releasing it lets the next trigger proceed.
        o.release_trigger();
        assert!(o.try_claim_trigger(), "a released claim must be re-acquirable");
        o.release_trigger();
    }

    #[test]
    fn trigger_claim_guard_releases_on_drop() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        {
            let _guard = TriggerClaimGuard::acquire(&o).expect("first claim");
            assert!(
                !o.try_claim_trigger(),
                "the claim must be exclusive while the guard is held"
            );
        }
        assert!(
            o.try_claim_trigger(),
            "dropping the guard must release the claim"
        );
        o.release_trigger();
    }

    #[test]
    fn cancel_clears_busy() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        o.cancel();
        assert!(!o.is_busy());
        assert!(o.last().is_none());
        let rect = LogicalRect {
            left: 0.0,
            top: 0.0,
            width: 10.0,
            height: 10.0,
        };
        assert!(matches!(
            o.finish(rect),
            Err(CaptureError::CapturedAlready)
        ));
    }

    #[test]
    fn presentation_success_keeps_capture_session() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let (path, _, _) = o.last().expect("full capture path");

        assert!(check_overlay_presentation(&o, None, "show", Ok(())).is_ok());
        assert!(o.is_busy());
        assert_eq!(o.last().expect("session remains").0, path);
        assert!(path.exists());

        o.cancel();
    }

    #[test]
    fn presentation_failure_cancels_session_and_allows_retry() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let (path, _, _) = o.last().expect("full capture path");

        let error = check_overlay_presentation(&o, None, "show", Err("test failure".to_string()))
            .expect_err("presentation failure should propagate");
        assert_eq!(error, "overlay show failed: test failure");
        assert!(!o.is_busy());
        assert!(o.last().is_none());
        assert!(!path.exists());

        assert!(o.start().is_ok(), "next capture should remain usable");
        let retry_path = o.last().expect("retry session").0;
        assert!(retry_path.exists());
        o.cancel();
    }

    #[test]
    fn finish_clamps_region_to_screen_bounds() {
        let provider = StubProvider::new();
        let o = CaptureOrchestrator::new(provider);
        assert!(o.start().is_ok());
        let rect = LogicalRect {
            left: 150.0,
            top: 50.0,
            width: 200.0,
            height: 200.0,
        };
        let session = o.finish(rect).expect("finish should succeed");
        assert_eq!(
            session.rect,
            LogicalRect {
                left: 150.0,
                top: 50.0,
                width: 50.0,
                height: 50.0,
            }
        );
        assert!(session.path.exists());
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn finish_passes_logical_rect_unscaled_to_provider_at_retina_scale() {
        let provider = StubProvider::new();
        let o = CaptureOrchestrator::new(provider);
        assert!(o.start().is_ok());
        o.set_scale(2.0);
        let rect = LogicalRect {
            left: 20.0,
            top: 10.0,
            width: 50.0,
            height: 30.0,
        };
        let session = o.finish(rect).expect("finish should succeed");
        assert_eq!(
            session.rect,
            LogicalRect {
                left: 20.0,
                top: 10.0,
                width: 50.0,
                height: 30.0,
            }
        );
        assert_eq!(session.scale, 2.0);
        assert!(session.path.exists());
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn reopen_copies_source_and_sets_session() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        o.cancel();
        let src = std::env::temp_dir().join("eisen-reopen-src.png");
        image::RgbaImage::new(30, 20).save(&src).unwrap();
        o.reopen(&src).expect("reopen should succeed");
        let (path, rect, scale) = o.last().expect("last session");
        assert_eq!(rect, LogicalRect { left: 0.0, top: 0.0, width: 30.0, height: 20.0 });
        assert_eq!(scale, 1.0);
        assert_ne!(path, src, "reopen must copy, not reuse the source file");
        assert!(path.exists());
        assert!(src.exists(), "the source file must be untouched");
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn reopen_missing_source_errors() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        let missing = std::env::temp_dir().join("eisen-reopen-missing.png");
        assert!(o.reopen(&missing).is_err());
        assert!(o.last().is_none());
    }

    #[test]
    fn reopen_rejects_while_busy_and_keeps_last() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let (live_path, _, _) = o.last().expect("full capture path");
        assert!(live_path.exists());
        let src = std::env::temp_dir().join("eisen-reopen-busy-src.png");
        image::RgbaImage::new(16, 16).save(&src).unwrap();
        let err = o.reopen(&src).expect_err("reopen while busy");
        assert!(
            err.contains("in progress"),
            "error should mention in progress, got: {err}"
        );
        let (still, _, _) = o.last().expect("last must survive");
        assert_eq!(still, live_path);
        assert!(live_path.exists(), "live full capture must not be deleted");
        assert!(o.is_busy());
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&live_path);
    }

    #[test]
    fn temp_capture_path_parent_is_eisen_session_dir() {
        let path = temp_capture_path("full");
        let parent = path.parent().expect("parent");
        assert_eq!(parent.file_name().and_then(|n| n.to_str()), Some("eisen"));
        assert_eq!(parent, crate::domain::path_guard::session_temp_dir());
    }

    #[test]
    #[cfg(unix)]
    fn session_temp_dir_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::domain::path_guard::session_temp_dir();
        let mode = std::fs::metadata(&dir)
            .expect("session dir metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "the eisen session dir must be 0700");
    }

    #[test]
    fn sweep_eisen_pngs_deletes_matching_names_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        let stale = dir.path().join("eisen-stale-cleanup.png");
        let keep = dir.path().join("not-a-session.png");
        std::fs::write(&stale, b"png").expect("plant stale png");
        std::fs::write(&keep, b"keep").expect("plant unrelated file");
        sweep_eisen_pngs(dir.path());
        assert!(!stale.exists(), "eisen-*.png in the swept dir must go");
        assert!(keep.exists(), "non-matching names must survive");
    }

    #[test]
    #[cfg(unix)]
    fn temp_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let rect = LogicalRect {
            left: 10.0,
            top: 20.0,
            width: 30.0,
            height: 20.0,
        };
        let session = o.finish(rect).expect("finish should succeed");
        let mode = std::fs::metadata(&session.path)
            .expect("session metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "the session temp PNG must be owner-only"
        );
        let _ = std::fs::remove_file(&session.path);
    }

    #[test]
    fn temp_files_are_cleaned_up() {
        let o = CaptureOrchestrator::new(StubProvider::new());
        assert!(o.start().is_ok());
        let (full, _, _) = o.last().expect("full capture path");
        let session = o
            .finish(LogicalRect {
                left: 0.0,
                top: 0.0,
                width: 50.0,
                height: 50.0,
            })
            .expect("finish should succeed");
        assert!(
            !full.exists(),
            "finish should delete the full-display temp PNG"
        );
        assert!(session.path.exists());
        assert!(o.start().is_ok());
        assert!(
            !session.path.exists(),
            "the next start should delete the previous region temp PNG"
        );
        o.cancel();
        assert!(o.last().is_none(), "cancel should drop the temp PNG");
    }
}
