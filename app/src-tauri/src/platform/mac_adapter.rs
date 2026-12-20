use crate::core::capture::ScreenProvider;
#[cfg(target_os = "macos")]
use crate::domain::display::{DisplayDescriptor, DisplayGeometry};
#[cfg(any(target_os = "macos", test))]
use crate::domain::region::LogicalRect;
use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::process::Command;

/// Convert a Cocoa bottom-left `NSScreen::frame()` (`(x, y, w, h)`) into a
/// top-left Y-down virtual desktop `LogicalRect` given the primary screen's
/// height (screens[0].frame().size.height in Cocoa points).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn macos_screen_to_virtual_rect(
    frame: (f64, f64, f64, f64),
    primary_height: f64,
) -> LogicalRect {
    let (x, y, w, h) = frame;
    LogicalRect {
        left: x,
        top: primary_height - (y + h),
        width: w,
        height: h,
    }
}

/// Convert a top-left Y-down virtual desktop `LogicalRect` back into a Cocoa
/// bottom-left `NSRect` tuple `(x, y, w, h)` using the primary screen height.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn virtual_rect_to_macos_frame(
    rect: LogicalRect,
    primary_height: f64,
) -> (f64, f64, f64, f64) {
    (
        rect.left,
        primary_height - (rect.top + rect.height),
        rect.width,
        rect.height,
    )
}

/// Convert a Cocoa bottom-left point (e.g. `NSEvent::mouseLocation()`) into a
/// top-left Y-down virtual desktop point.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn macos_point_to_virtual(point: (f64, f64), primary_height: f64) -> (f64, f64) {
    (point.0, primary_height - point.1)
}

/// Which screen frame contains `point`, both in the **same** coordinate
/// space (Cocoa bottom-left for `NSEvent::mouseLocation` + `NSScreen::frame`).
/// If the point is in no frame, index `0` (first screen / main).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn screen_index_containing(point: (f64, f64), frames: &[(f64, f64, f64, f64)]) -> usize {
    for (i, &(x, y, w, h)) in frames.iter().enumerate() {
        if point.0 >= x && point.0 < x + w && point.1 >= y && point.1 < y + h {
            return i;
        }
    }
    0
}

/// macOS screen capture via the system `screencapture` CLI.
///
/// Requires Screen Recording permission (TCC). `capture_display` takes a
/// clean full-screen PNG before the overlay window opens, and the
/// orchestrator crops the region from this clean full capture so no
/// overlay UI or selection borders are ever recorded in the saved image.
pub struct MacAdapter;

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct ActiveScreen {
    /// 1-based `screencapture -D` index (not a CGDirectDisplayID).
    display: u32,
    scale: f64,
    geometry: crate::core::capture::DisplayGeometry,
    /// CGDirectDisplayID, 0 when AppKit does not report one.
    display_id: u32,
}

#[cfg(target_os = "macos")]
static LAST_ACTIVE: std::sync::Mutex<Option<ActiveScreen>> = std::sync::Mutex::new(None);
#[cfg(target_os = "macos")]
static LAST_PRIMARY_HEIGHT: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
#[cfg(target_os = "macos")]
static LAST_ALL_SCREENS: std::sync::Mutex<Vec<ActiveScreen>> = std::sync::Mutex::new(Vec::new());

#[cfg(target_os = "macos")]
fn on_main<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    if objc2::MainThreadMarker::new().is_some() {
        f()
    } else {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        dispatch2::DispatchQueue::main().exec_sync(move || {
            let _ = tx.send(f());
        });
        rx.recv().expect("main-queue screen resolve")
    }
}

#[cfg(target_os = "macos")]
fn screen_display_id(screen: &objc2_app_kit::NSScreen) -> u32 {
    use objc2::rc::Retained;
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    let key = objc2_foundation::NSString::from_str("NSScreenNumber");
    unsafe {
        let description: Retained<AnyObject> = msg_send![screen, deviceDescription];
        let number: Option<Retained<AnyObject>> = msg_send![&*description, objectForKey: &*key];
        number.map_or(0, |number| msg_send![&*number, unsignedIntValue])
    }
}

#[cfg(target_os = "macos")]
fn describe_screen(
    screen: &objc2_app_kit::NSScreen,
    index: usize,
    primary_height: f64,
) -> (ActiveScreen, DisplayDescriptor) {
    let frame = screen.frame();
    let backing = screen.convertRectToBacking(frame);
    let scale = if frame.size.width > 0.0 {
        backing.size.width / frame.size.width
    } else {
        1.0
    };
    let display_id = screen_display_id(screen);
    let virtual_rect = macos_screen_to_virtual_rect(
        (frame.origin.x, frame.origin.y, frame.size.width, frame.size.height),
        primary_height,
    );
    let pixel_width = backing.size.width.round() as u32;
    let pixel_height = backing.size.height.round() as u32;
    let descriptor = DisplayDescriptor {
        id: if display_id != 0 {
            display_id.to_string()
        } else {
            format!("mac-{}", index + 1)
        },
        index,
        virtual_rect,
        pixel_width,
        pixel_height,
        scale,
        css_per_virtual: 1.0,
        pixels_per_virtual: scale,
        is_primary: index == 0,
    };
    let active = ActiveScreen {
        display: (index as u32) + 1,
        scale,
        display_id,
        geometry: descriptor.to_display_geometry(),
    };
    (active, descriptor)
}

#[cfg(target_os = "macos")]
fn enumerate_macos_screens() -> (f64, Vec<(ActiveScreen, DisplayDescriptor)>) {
    on_main(|| {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSScreen;

        let mtm = MainThreadMarker::new().expect("AppKit screen list is main-thread-only");
        let screens = NSScreen::screens(mtm);
        let n = screens.count();
        if n == 0 {
            return (0.0, Vec::new());
        }
        let primary_height = screens.objectAtIndex(0).frame().size.height;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            out.push(describe_screen(&screens.objectAtIndex(i), i, primary_height));
        }
        (primary_height, out)
    })
}

#[cfg(target_os = "macos")]
pub fn last_primary_height() -> f64 {
    *LAST_PRIMARY_HEIGHT.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(target_os = "macos")]
fn resolve_active_screen() -> ActiveScreen {
    on_main(|| {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSEvent, NSScreen};

        let mtm = MainThreadMarker::new().expect("AppKit screen list is main-thread-only");
        let loc = NSEvent::mouseLocation();
        let screens = NSScreen::screens(mtm);
        let n = screens.count();
        if n == 0 {
            return ActiveScreen {
                display: 1,
                scale: 1.0,
                display_id: 0,
                geometry: DisplayGeometry {
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    scale: 1.0,
                },
            };
        }
        let primary_height = screens.objectAtIndex(0).frame().size.height;
        let mut frames = Vec::with_capacity(n);
        for i in 0..n {
            let f = screens.objectAtIndex(i).frame();
            frames.push((f.origin.x, f.origin.y, f.size.width, f.size.height));
        }
        let idx = screen_index_containing((loc.x, loc.y), &frames);
        describe_screen(&screens.objectAtIndex(idx), idx, primary_height).0
    })
}

#[cfg(target_os = "macos")]
fn resolve_and_store() -> ActiveScreen {
    let screen = resolve_active_screen();
    *LAST_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(screen);
    screen
}

/// 0-based index of the display selected by the cursor during the last capture.
#[cfg(target_os = "macos")]
pub fn active_display_index() -> Option<usize> {
    LAST_ACTIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| (s.display as usize).saturating_sub(1))
}

impl ScreenProvider for MacAdapter {
    fn capture_display(&self, display: u32, out: &Path) -> Result<(), String> {
        // ScreenCaptureKit skips a process spawn and PNG compression, which
        // cuts capture to backdrop from about 190 ms to 120 ms on an M3 Pro. Any
        // failure, a permission one included, falls through to `screencapture`,
        // which also covers macOS below 14.
        #[cfg(target_os = "macos")]
        {
            let active = *LAST_ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(screen) = active.filter(|s| s.display == display && s.display_id != 0) {
                let size = (screen.geometry.width, screen.geometry.height);
                match screen_capture_kit::capture(screen.display_id, size, out) {
                    Ok(()) => return Ok(()),
                    Err(e) => eprintln!("[eisen] ScreenCaptureKit failed, using screencapture: {e}"),
                }
            }
        }
        let mut cmd = Command::new("screencapture");
        cmd.arg("-x").arg("-t").arg("png");
        // 2026-09-06, macOS: `screencapture -D` is 1-based (`-D 1` is main
        // display, `-D 2` secondary, …). Passing a CGDirectDisplayID (e.g.
        // 69733440) fails with "Invalid display specified". `active_display`
        // returns the 1-based index into `NSScreen::screens`.
        if display >= 1 {
            cmd.arg(format!("-D{display}"));
        }
        cmd.arg(out);
        run(cmd, out)
    }

    fn active_display(&self) -> Result<u32, String> {
        #[cfg(target_os = "macos")]
        {
            Ok(resolve_and_store().display)
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(0)
        }
    }

    fn active_scale(&self) -> f64 {
        #[cfg(target_os = "macos")]
        {
            LAST_ACTIVE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|s| s.scale)
                .unwrap_or_else(|| resolve_and_store().scale)
        }
        #[cfg(not(target_os = "macos"))]
        {
            1.0
        }
    }

    #[cfg(target_os = "macos")]
    fn active_geometry(&self) -> Option<DisplayGeometry> {
        LAST_ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|s| s.geometry)
    }

    #[cfg(target_os = "macos")]
    fn select_display(&self, target: DisplayGeometry) -> Option<u32> {
        let screen = on_main(move || {
            let mtm = objc2::MainThreadMarker::new().expect("AppKit screen list is main-thread-only");
            let screens = objc2_app_kit::NSScreen::screens(mtm);
            let n = screens.count();
            if n == 0 {
                return None;
            }
            let primary_height = screens.objectAtIndex(0).frame().size.height;
            (0..n)
                .map(|i| describe_screen(&screens.objectAtIndex(i), i, primary_height).0)
                .find(|screen| screen.geometry == target)
        })?;
        *LAST_ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(screen);
        Some(screen.display)
    }

    #[cfg(target_os = "macos")]
    fn list_displays(&self) -> Result<Vec<DisplayDescriptor>, String> {
        let (primary_height, items) = enumerate_macos_screens();
        if items.is_empty() {
            return Err("no displays found".to_string());
        }
        *LAST_PRIMARY_HEIGHT.lock().unwrap_or_else(|e| e.into_inner()) = primary_height;
        let actives: Vec<ActiveScreen> = items.iter().map(|(a, _)| *a).collect();
        let descriptors: Vec<DisplayDescriptor> = items.into_iter().map(|(_, d)| d).collect();
        *LAST_ALL_SCREENS.lock().unwrap_or_else(|e| e.into_inner()) = actives;
        Ok(descriptors)
    }

    #[cfg(target_os = "macos")]
    fn cursor_virtual_point(&self) -> Option<(f64, f64)> {
        Some(on_main(|| {
            use objc2::MainThreadMarker;
            use objc2_app_kit::{NSEvent, NSScreen};

            let mtm = MainThreadMarker::new().expect("AppKit screen list is main-thread-only");
            let screens = NSScreen::screens(mtm);
            let primary_height = if screens.count() > 0 {
                screens.objectAtIndex(0).frame().size.height
            } else {
                0.0
            };
            let loc = NSEvent::mouseLocation();
            macos_point_to_virtual((loc.x, loc.y), primary_height)
        }))
    }

    #[cfg(target_os = "macos")]
    fn capture_displays(&self, displays: &[DisplayDescriptor], outs: &[PathBuf]) -> Result<(), String> {
        if displays.len() != outs.len() {
            return Err("display/output path count mismatch".to_string());
        }
        if displays.is_empty() {
            return Err("no displays to capture".to_string());
        }

        let actives = LAST_ALL_SCREENS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        let items: Vec<(u32, (u32, u32), &Path, u32)> = displays
            .iter()
            .zip(outs.iter())
            .map(|(d, out)| {
                let display_id = actives
                    .iter()
                    .find(|a| a.display == (d.index as u32) + 1)
                    .map(|a| a.display_id)
                    .or_else(|| d.id.parse::<u32>().ok())
                    .unwrap_or(0);
                (
                    display_id,
                    (d.pixel_width, d.pixel_height),
                    out.as_path(),
                    (d.index as u32) + 1,
                )
            })
            .collect();

        let sck_items: Vec<(u32, (u32, u32), &Path)> = items
            .iter()
            .filter(|(id, _, _, _)| *id != 0)
            .map(|(id, size, out, _)| (*id, *size, *out))
            .collect();

        let mut failed_indices: Vec<usize> = Vec::new();
        if sck_items.len() == items.len() {
            let results = screen_capture_kit::capture_many(&sck_items);
            for (idx, res) in results.into_iter().enumerate() {
                if let Err(err) = res {
                    eprintln!(
                        "[eisen] ScreenCaptureKit failed for display {}, using screencapture: {err}",
                        items[idx].3
                    );
                    failed_indices.push(idx);
                }
            }
        } else {
            failed_indices = (0..items.len()).collect();
        }

        if failed_indices.is_empty() {
            return Ok(());
        }

        // Spawn `screencapture` concurrently for any display not captured by SCK.
        let mut children = Vec::with_capacity(failed_indices.len());
        for idx in failed_indices {
            let (_, _, out, disp_num) = items[idx];
            let mut cmd = Command::new("screencapture");
            cmd.arg("-x").arg("-t").arg("png");
            if disp_num >= 1 {
                cmd.arg(format!("-D{disp_num}"));
            }
            cmd.arg(out);
            let child = cmd
                .spawn()
                .map_err(|e| format!("failed to spawn screencapture: {e}"))?;
            children.push((child, out));
        }

        let mut first_err: Option<String> = None;
        for (mut child, out) in children {
            match wait_screencapture(&mut child, out) {
                Ok(()) => {}
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            for out in outs {
                let _ = std::fs::remove_file(out);
            }
            return Err(err);
        }
        Ok(())
    }
}

fn validate_screencapture_output(status: std::process::ExitStatus, out: &Path) -> Result<(), String> {
    if !status.success() {
        let _ = std::fs::remove_file(out);
        return Err("macOS Screen Recording permission required. Please grant permission in System Settings -> Privacy & Security -> Screen Recording.".to_string());
    }
    let meta = std::fs::metadata(out);
    if meta.is_err() || meta.unwrap().len() == 0 {
        let _ = std::fs::remove_file(out);
        return Err("macOS Screen Recording permission required. Please grant permission in System Settings -> Privacy & Security -> Screen Recording.".to_string());
    }
    crate::core::capture::restrict_permissions(out);
    Ok(())
}

#[cfg(target_os = "macos")]
fn wait_screencapture(child: &mut std::process::Child, out: &Path) -> Result<(), String> {
    let status = child
        .wait()
        .map_err(|e| format!("failed to run screencapture: {e}"))?;
    validate_screencapture_output(status, out)
}

fn run(mut cmd: Command, out: &Path) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("failed to run screencapture: {e}"))?;
    validate_screencapture_output(status, out)
}

/// Whether this process currently holds the macOS Screen Recording (TCC)
/// grant. Non-prompting: `CGPreflightScreenCaptureAccess` only reports
/// status, it never shows a system dialog. Prompting is a deliberate
/// non-goal — the user clicks through to Settings instead.
///
/// Caveats: some macOS versions cache the preflight result per process, so a
/// grant made while EiSen is running may still read `false` until relaunch.
/// The result is also tied to the signed bundle identity — `tauri dev` can
/// differ from a bundled `.app`.
#[cfg(target_os = "macos")]
pub fn has_screen_permission() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Other platforms have no equivalent TCC gate; report granted so the hub
/// renders no banner.
#[cfg(not(target_os = "macos"))]
pub fn has_screen_permission() -> bool {
    true
}

/// Open System Settings directly on Privacy & Security → Screen Recording.
/// The pane URL is a fixed constant — never parameterized from user input.
#[cfg(target_os = "macos")]
pub fn open_screen_permission_settings() -> Result<(), String> {
    let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
    std::process::Command::new("open")
        .arg(url)
        .status()
        .map_err(|e| format!("failed to open System Settings: {e}"))
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err("System Settings did not open".into())
            }
        })
}

#[cfg(not(target_os = "macos"))]
pub fn open_screen_permission_settings() -> Result<(), String> {
    Ok(())
}

/// Reveal a saved file in Finder. The path comes from a validated IPC argument
/// and is passed as one argv entry, never through a shell.
#[cfg(target_os = "macos")]
pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open Finder: {e}"))
}

/// Keep the feedback window above other apps, full-screen ones included, and
/// monitor local left-mouse events so async drag initiation always has a valid
/// AppKit mouse event even if the cursor moves fast or exits the card.
#[cfg(target_os = "macos")]
pub fn elevate_feedback_window(window: &tauri::WebviewWindow) {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2_app_kit::{
        NSEvent, NSEventMask, NSEventType, NSWindow, NSWindowCollectionBehavior,
    };
    use std::ptr::NonNull;

    if let Ok(ns_win_ptr) = window.ns_window() {
        let ns_win = ns_win_ptr as *mut NSWindow;
        unsafe {
            let win: &NSWindow = &*ns_win;
            win.setLevel(1000);
            win.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            FEEDBACK_WINDOW_NUMBER.with(|slot| slot.set(Some(win.windowNumber())));
            let needs_monitor = FEEDBACK_EVENT_MONITOR.with(|slot| slot.borrow().is_none());
            if needs_monitor {
                let mask = NSEventMask::LeftMouseDown
                    | NSEventMask::LeftMouseDragged
                    | NSEventMask::LeftMouseUp;
                let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
                    let ev = event.as_ref();
                    let matches_window = FEEDBACK_WINDOW_NUMBER
                        .with(|slot| slot.get() == Some(ev.windowNumber()));
                    if matches_window {
                        match ev.r#type() {
                            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged => {
                                if let Some(retained) = Retained::retain(event.as_ptr()) {
                                    FEEDBACK_DRAG_EVENT
                                        .with(|slot| *slot.borrow_mut() = Some(retained));
                                }
                            }
                            NSEventType::LeftMouseUp => {
                                FEEDBACK_DRAG_EVENT.with(|slot| *slot.borrow_mut() = None);
                            }
                            _ => {}
                        }
                    }
                    event.as_ptr()
                });
                if let Some(monitor) =
                    NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block)
                {
                    FEEDBACK_EVENT_MONITOR.with(|slot| *slot.borrow_mut() = Some(monitor));
                }
            }
        }
    }
}

/// Cancel any in-flight AppKit frame or opacity animation on `win`.
#[cfg(target_os = "macos")]
fn stop_feedback_animations(win: &objc2_app_kit::NSWindow, reset_alpha: bool) {
    use objc2_app_kit::{NSAnimatablePropertyContainer, NSAnimationContext};

    NSAnimationContext::beginGrouping();
    NSAnimationContext::currentContext().setDuration(0.0);
    if reset_alpha {
        win.animator().setAlphaValue(1.0);
    }
    win.animator().setFrame_display(win.frame(), false);
    NSAnimationContext::endGrouping();
}

/// Clear drag/fade state cleanly whenever the feedback window resets or hides.
#[cfg(target_os = "macos")]
fn reset_feedback_window_state(win: &objc2_app_kit::NSWindow) {
    FEEDBACK_WINDOW_GEN.with(|slot| slot.set(slot.get().wrapping_add(1)));
    ACTIVE_FEEDBACK_DRAG_ID.with(|slot| slot.set(None));
    FEEDBACK_HOME_FRAME.with(|slot| slot.set(None));
    release_webview_mouse_press(win);
    stop_feedback_animations(win, true);
    win.setIgnoresMouseEvents(false);
    win.setAlphaValue(1.0);
}

#[cfg(target_os = "macos")]
fn with_ns_window_on_main<F>(window: &tauri::WebviewWindow, op: F)
where
    F: FnOnce(&objc2_app_kit::NSWindow) + Send + 'static,
{
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSWindow;

    let invoke = |win_ref: &tauri::WebviewWindow, f: F| {
        if let Ok(ns_win_ptr) = win_ref.ns_window() {
            let win: &NSWindow = unsafe { &*(ns_win_ptr as *mut NSWindow) };
            f(win);
        }
    };

    if MainThreadMarker::new().is_some() {
        invoke(window, op);
    } else {
        let win_clone = window.clone();
        let _ = window.run_on_main_thread(move || {
            invoke(&win_clone, op);
        });
    }
}

/// Cancel any lingering drag animation and restore hit-testing/opacity on the feedback window.
#[cfg(target_os = "macos")]
pub fn prepare_feedback_window(window: &tauri::WebviewWindow) {
    with_ns_window_on_main(window, reset_feedback_window_state);
}

/// Show a window without making it key, so typing stays in the user's app.
#[cfg(target_os = "macos")]
pub fn show_without_activation(window: &tauri::WebviewWindow) {
    with_ns_window_on_main(window, |win| {
        reset_feedback_window_state(win);
        win.orderFrontRegardless();
    });
}

/// Full-display grabs through `SCScreenshotManager` (macOS 14). The framework is
/// loaded at runtime, since linking it would stop the app launching on macOS 11.
#[cfg(target_os = "macos")]
mod screen_capture_kit {
    use block2::RcBlock;
    use objc2::msg_send;
    use objc2::rc::{Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSArray, NSError};
    use std::ffi::{c_char, c_int, c_void};
    use std::path::Path;
    use std::sync::mpsc::sync_channel;
    use std::sync::{Mutex, Once};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(2);
    const SC_CAPTURE_RESOLUTION_BEST: isize = 2;
    /// 8-bit BGRA: little-endian 32-bit with premultiplied alpha first.
    const BITMAP_INFO_BGRA: u32 = 0x2002;
    const RTLD_LAZY: c_int = 1;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {}

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn CGImageGetWidth(image: *const c_void) -> usize;
        fn CGImageGetHeight(image: *const c_void) -> usize;
        fn CGImageGetBytesPerRow(image: *const c_void) -> usize;
        fn CGImageGetBitmapInfo(image: *const c_void) -> u32;
        fn CGImageGetDataProvider(image: *const c_void) -> *const c_void;
        fn CGDataProviderCopyData(provider: *const c_void) -> *const c_void;
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
        fn CFDataGetLength(data: *const c_void) -> isize;
        fn CFRetain(object: *const c_void) -> *const c_void;
        fn CFRelease(object: *const c_void);
    }

    /// A retained CoreFoundation object, released on drop.
    struct Cf(*const c_void);
    unsafe impl Send for Cf {}
    impl Drop for Cf {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) };
        }
    }

    struct Filter {
        size: (u32, u32),
        filter: Retained<AnyObject>,
    }
    // SCContentFilter is immutable once created and is only passed to
    // ScreenCaptureKit, which takes it from any queue.
    unsafe impl Send for Filter {}

    struct SendFilter(Retained<AnyObject>);
    unsafe impl Send for SendFilter {}
    impl SendFilter {
        fn as_obj(&self) -> &AnyObject {
            &self.0
        }
    }

    /// Listing shareable content costs about 40 ms, so filters are cached per
    /// `CGDirectDisplayID` until a display's size changes or a grab fails.
    static FILTERS: Mutex<Option<std::collections::HashMap<u32, Filter>>> = Mutex::new(None);

    fn manager_class() -> Option<&'static AnyClass> {
        static LOAD: Once = Once::new();
        LOAD.call_once(|| unsafe {
            dlopen(
                c"/System/Library/Frameworks/ScreenCaptureKit.framework/ScreenCaptureKit".as_ptr(),
                RTLD_LAZY,
            );
        });
        AnyClass::get(c"SCScreenshotManager")
    }

    fn error_text(error: *mut NSError) -> String {
        unsafe { error.as_ref() }
            .map(|e| e.localizedDescription().to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    }

    fn make_filters(display_ids: &[u32]) -> Result<std::collections::HashMap<u32, Retained<AnyObject>>, String> {
        struct ShareableList(Retained<NSArray<AnyObject>>);
        unsafe impl Send for ShareableList {}

        let (tx, rx) = sync_channel(1);
        let block = RcBlock::new(move |content: *mut AnyObject, error: *mut NSError| {
            if content.is_null() {
                let _ = tx.send(Err(error_text(error)));
                return;
            }
            let displays: Retained<NSArray<AnyObject>> = unsafe { msg_send![content, displays] };
            let _ = tx.send(Ok(ShareableList(displays)));
        });
        let class = AnyClass::get(c"SCShareableContent").ok_or("SCShareableContent is unavailable")?;
        let _: () = unsafe { msg_send![class, getShareableContentWithCompletionHandler: &*block] };
        let list = rx.recv_timeout(TIMEOUT).map_err(|e| e.to_string())??;

        let filter_cls = AnyClass::get(c"SCContentFilter").ok_or("SCContentFilter is unavailable")?;
        let none: Retained<NSArray<AnyObject>> = NSArray::new();
        let mut created = std::collections::HashMap::with_capacity(display_ids.len());
        for &target_id in display_ids {
            if let Some(display) = list.0.iter().find(|display| {
                let id: u32 = unsafe { msg_send![&**display, displayID] };
                id == target_id
            }) {
                let filter: Retained<AnyObject> = unsafe {
                    let alloc: Allocated<AnyObject> = msg_send![filter_cls, alloc];
                    msg_send![alloc, initWithDisplay: &*display, excludingWindows: &*none]
                };
                created.insert(target_id, filter);
            }
        }
        Ok(created)
    }

    fn grab(manager: &AnyClass, filter: &AnyObject, size: (u32, u32)) -> Result<Cf, String> {
        let class = AnyClass::get(c"SCStreamConfiguration").ok_or("SCStreamConfiguration is unavailable")?;
        let config: Retained<AnyObject> = unsafe { msg_send![class, new] };
        unsafe {
            let _: () = msg_send![&*config, setWidth: size.0 as isize];
            let _: () = msg_send![&*config, setHeight: size.1 as isize];
            let _: () = msg_send![&*config, setShowsCursor: false];
            let _: () = msg_send![&*config, setCaptureResolution: SC_CAPTURE_RESOLUTION_BEST];
        }
        let (tx, rx) = sync_channel(1);
        let block = RcBlock::new(move |image: *const c_void, error: *mut NSError| {
            let _ = tx.send(if image.is_null() {
                Err(error_text(error))
            } else {
                Ok(Cf(unsafe { CFRetain(image) }))
            });
        });
        let _: () = unsafe {
            msg_send![manager, captureImageWithFilter: filter, configuration: &*config, completionHandler: &*block]
        };
        rx.recv_timeout(TIMEOUT).map_err(|e| e.to_string())?
    }

    fn write_png(image: &Cf, out: &Path) -> Result<(), String> {
        let (width, height, stride, info) = unsafe {
            (
                CGImageGetWidth(image.0),
                CGImageGetHeight(image.0),
                CGImageGetBytesPerRow(image.0),
                CGImageGetBitmapInfo(image.0),
            )
        };
        if info != BITMAP_INFO_BGRA {
            return Err(format!("unexpected bitmap info {info:#x}"));
        }
        let data = Cf(unsafe { CGDataProviderCopyData(CGImageGetDataProvider(image.0)) });
        if data.0.is_null() {
            return Err("captured image has no data".to_string());
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(CFDataGetBytePtr(data.0), CFDataGetLength(data.0) as usize)
        };
        let rgba = bgra_rows_to_rgba(bytes, width, height, stride)?;
        write_uncompressed_png(&rgba, width as u32, height as u32, out)
    }

    /// The backdrop is only an intermediate, and `crop_png` compresses what
    /// the user keeps, so skipping compression here costs nothing lasting.
    pub(super) fn write_uncompressed_png(
        rgba: &[u8],
        width: u32,
        height: u32,
        out: &Path,
    ) -> Result<(), String> {
        crate::core::compositor::write_uncompressed_rgba_png(rgba, width, height, out)
    }

    /// A display has no transparency, so alpha is written as opaque.
    pub(super) fn bgra_rows_to_rgba(
        bytes: &[u8],
        width: usize,
        height: usize,
        stride: usize,
    ) -> Result<Vec<u8>, String> {
        if stride < width * 4 || bytes.len() < stride * height {
            return Err("captured image is smaller than its header says".to_string());
        }
        let mut rgba = Vec::with_capacity(width * height * 4);
        for row in bytes.chunks_exact(stride.max(1)).take(height) {
            for [b, g, r, _] in row[..width * 4].as_chunks::<4>().0 {
                rgba.extend_from_slice(&[*r, *g, *b, 255]);
            }
        }
        Ok(rgba)
    }

    fn resolve_filters(items: &[(u32, (u32, u32), &Path)]) -> Result<Vec<SendFilter>, String> {
        let missing: Vec<(u32, (u32, u32))> = {
            let mut guard = FILTERS.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(std::collections::HashMap::new);
            items
                .iter()
                .filter(|(id, size, _)| {
                    !map.get(id).is_some_and(|f| f.size == *size)
                })
                .map(|(id, size, _)| (*id, *size))
                .collect()
        };

        if !missing.is_empty() {
            let missing_ids: Vec<u32> = missing.iter().map(|(id, _)| *id).collect();
            let created = make_filters(&missing_ids)?;
            let mut guard = FILTERS.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(std::collections::HashMap::new);
            for (id, size) in missing {
                if let Some(filter) = created.get(&id) {
                    map.insert(
                        id,
                        Filter {
                            size,
                            filter: filter.clone(),
                        },
                    );
                }
            }
        }

        let guard = FILTERS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.as_ref().ok_or("no filter map")?;
        let mut out = Vec::with_capacity(items.len());
        for (id, size, _) in items {
            let entry = map
                .get(id)
                .filter(|f| f.size == *size)
                .ok_or_else(|| format!("display {id} not shareable"))?;
            out.push(SendFilter(entry.filter.clone()));
        }
        Ok(out)
    }

    pub(super) fn capture_many(items: &[(u32, (u32, u32), &Path)]) -> Vec<Result<(), String>> {
        let Some(manager) = manager_class() else {
            return items.iter().map(|_| Err("needs macOS 14".to_string())).collect();
        };
        let filters = match resolve_filters(items) {
            Ok(f) => f,
            Err(e) => return items.iter().map(|_| Err(e.clone())).collect(),
        };

        let results: Vec<Result<(), String>> = std::thread::scope(|s| {
            let handles: Vec<_> = items
                .iter()
                .zip(filters)
                .map(|((_, size, out), filter)| {
                    let sz = *size;
                    let path = *out;
                    s.spawn(move || {
                        grab(manager, filter.as_obj(), sz)
                            .and_then(|image| write_png(&image, path))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err("SCK worker panicked".to_string())))
                .collect()
        });

        let mut failed_ids = Vec::new();
        for (idx, res) in results.iter().enumerate() {
            if res.is_err() {
                failed_ids.push(items[idx].0);
                let _ = std::fs::remove_file(items[idx].2);
            }
        }
        if !failed_ids.is_empty() {
            let mut guard = FILTERS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(map) = guard.as_mut() {
                for id in failed_ids {
                    map.remove(&id);
                }
            }
        }
        results
    }

    pub(super) fn capture(display_id: u32, size: (u32, u32), out: &Path) -> Result<(), String> {
        capture_many(&[(display_id, size, out)])
            .into_iter()
            .next()
            .unwrap_or_else(|| Err("no capture result".to_string()))
    }
}

#[cfg(all(test, target_os = "macos"))]
mod screen_capture_kit_tests {
    use super::screen_capture_kit::{bgra_rows_to_rgba, write_uncompressed_png};

    #[test]
    fn bgra_conversion_skips_row_padding_and_makes_pixels_opaque() {
        // Two rows of two pixels; each row has 4 padding bytes.
        let bytes = [
            1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 99, 99, //
            7, 8, 9, 0, 10, 11, 12, 0, 99, 99, 99, 99,
        ];
        assert_eq!(
            bgra_rows_to_rgba(&bytes, 2, 2, 12).unwrap(),
            [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255]
        );
    }

    #[test]
    fn bgra_conversion_rejects_a_short_buffer() {
        assert!(bgra_rows_to_rgba(&[0; 15], 2, 2, 8).is_err());
        assert!(bgra_rows_to_rgba(&[0; 16], 2, 2, 4).is_err());
    }

    #[test]
    fn uncompressed_png_reads_back_with_the_same_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("eisen-full.png");
        let rgba = [3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255];
        write_uncompressed_png(&rgba, 2, 2, &out).unwrap();
        assert_eq!(crate::core::capture::png_dimensions(&out), Some((2, 2)));
        assert_eq!(image::open(&out).unwrap().to_rgba8().as_raw(), &rgba);
    }
}

/// Answers AppKit during a file drag: dropping copies, so Finder never moves
/// the file away, moves the floating preview window with the pointer, and
/// returns it smoothly on cancel or fades it out cleanly on drop.
#[cfg(target_os = "macos")]
mod file_drag {
    use super::{drag_outcome_for_operation, feedback_drag_is_current, DragOutcome, FILE_DRAG_SOURCES};
    use crate::core::capture::PreviewDragLease;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol};
    use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAnimatablePropertyContainer, NSAnimationContext, NSDragOperation, NSDraggingContext,
        NSDraggingSession, NSDraggingSource, NSEvent, NSWindow,
    };
    use objc2_foundation::{NSPoint, NSRect};
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use tauri::{Emitter, Manager};

    pub struct DragSourceState {
        app: tauri::AppHandle,
        feedback_id: u64,
        drag_id: u64,
        window_gen: u64,
        home_frame: NSRect,
        drag_start_origin: NSPoint,
        start_mouse: NSPoint,
        preview: RefCell<Option<PreviewDragLease>>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "EiSenFileDragSource"]
        #[ivars = DragSourceState]
        pub struct FileDragSource;

        unsafe impl NSObjectProtocol for FileDragSource {}

        unsafe impl NSDraggingSource for FileDragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn operation_mask(
                &self,
                _session: &NSDraggingSession,
                _context: NSDraggingContext,
            ) -> NSDragOperation {
                NSDragOperation::Copy
            }

            #[unsafe(method(draggingSession:willBeginAtPoint:))]
            fn will_begin(&self, _session: &NSDraggingSession, _at: NSPoint) {
                let state = self.ivars();
                if !feedback_drag_is_current(state.drag_id, state.window_gen) {
                    return;
                }
                if let Some(win_ref) = state.app.get_webview_window("feedback") {
                    if let Ok(ns_win_ptr) = win_ref.ns_window() {
                        let win: &NSWindow = unsafe { &*(ns_win_ptr as *mut NSWindow) };
                        super::stop_feedback_animations(win, false);
                        win.setIgnoresMouseEvents(true);
                    }
                }
            }

            #[unsafe(method(draggingSession:movedToPoint:))]
            fn moved_to(&self, _session: &NSDraggingSession, _screen_point: NSPoint) {
                let state = self.ivars();
                if !feedback_drag_is_current(state.drag_id, state.window_gen) {
                    return;
                }
                if let Some(win_ref) = state.app.get_webview_window("feedback") {
                    if let Ok(ns_win_ptr) = win_ref.ns_window() {
                        let win: &NSWindow = unsafe { &*(ns_win_ptr as *mut NSWindow) };
                        let mouse = NSEvent::mouseLocation();
                        let (x, y) = super::window_origin_for_drag(
                            (state.drag_start_origin.x, state.drag_start_origin.y),
                            (state.start_mouse.x, state.start_mouse.y),
                            (mouse.x, mouse.y),
                        );
                        win.setFrameOrigin(NSPoint::new(x, y));
                    }
                }
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, _session: &NSDraggingSession, _at: NSPoint, operation: NSDragOperation) {
                let state = self.ivars();
                if feedback_drag_is_current(state.drag_id, state.window_gen) {
                    if let Some(window) = state.app.get_webview_window("feedback") {
                        if let Ok(ns_win_ptr) = window.ns_window() {
                            let win: &NSWindow = unsafe { &*(ns_win_ptr as *mut NSWindow) };
                            win.setIgnoresMouseEvents(false);
                            super::release_webview_mouse_press(win);

                            match drag_outcome_for_operation(operation.0) {
                                DragOutcome::Cancelled => {
                                    let _ = window.emit("feedback-drag-ended", state.feedback_id);
                                    let home_frame = state.home_frame;
                                    let drag_id = state.drag_id;
                                    let window_gen = state.window_gen;
                                    let changes = RcBlock::new(
                                        move |ctx: NonNull<NSAnimationContext>| {
                                            let ctx = unsafe { ctx.as_ref() };
                                            ctx.setDuration(0.22);
                                            win.animator().setFrame_display(home_frame, true);
                                        },
                                    );
                                    let completion = RcBlock::new(move || {
                                        if feedback_drag_is_current(drag_id, window_gen) {
                                            super::ACTIVE_FEEDBACK_DRAG_ID
                                                .with(|slot| slot.set(None));
                                            super::FEEDBACK_HOME_FRAME
                                                .with(|slot| slot.set(None));
                                        }
                                    });
                                    NSAnimationContext::runAnimationGroup_completionHandler(
                                        &changes,
                                        Some(&completion),
                                    );
                                }
                                DragOutcome::Dropped => {
                                    super::ACTIVE_FEEDBACK_DRAG_ID.with(|slot| slot.set(None));
                                    super::FEEDBACK_HOME_FRAME.with(|slot| slot.set(None));
                                    let lease = state.preview.borrow_mut().take();
                                    let app = state.app.clone();
                                    let feedback_id = state.feedback_id;
                                    let window_gen = state.window_gen;
                                    let changes = RcBlock::new(
                                        move |ctx: NonNull<NSAnimationContext>| {
                                            let ctx = unsafe { ctx.as_ref() };
                                            ctx.setDuration(0.12);
                                            win.animator().setAlphaValue(0.0);
                                        },
                                    );
                                    let completion = RcBlock::new(move || {
                                        let _keep_lease = &lease;
                                        let still_same_window = super::FEEDBACK_WINDOW_GEN
                                            .with(|slot| slot.get() == window_gen);
                                        if still_same_window {
                                            if let Some(win_ref) =
                                                app.get_webview_window("feedback")
                                            {
                                                let _ = win_ref
                                                    .emit("feedback-drag-dropped", feedback_id);
                                            }
                                        }
                                    });
                                    NSAnimationContext::runAnimationGroup_completionHandler(
                                        &changes,
                                        Some(&completion),
                                    );
                                }
                            }
                        } else {
                            super::ACTIVE_FEEDBACK_DRAG_ID.with(|slot| slot.set(None));
                            super::FEEDBACK_HOME_FRAME.with(|slot| slot.set(None));
                            let _ = window.emit("feedback-drag-ended", state.feedback_id);
                        }
                    }
                }
                let _source = FILE_DRAG_SOURCES
                    .with(|sources| sources.borrow_mut().remove(&state.drag_id));
            }
        }
    );

    impl FileDragSource {
        #[allow(clippy::too_many_arguments)]
        pub fn new(
            app: tauri::AppHandle,
            feedback_id: u64,
            drag_id: u64,
            window_gen: u64,
            home_frame: NSRect,
            drag_start_origin: NSPoint,
            start_mouse: NSPoint,
            preview: PreviewDragLease,
            mtm: MainThreadMarker,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(DragSourceState {
                app,
                feedback_id,
                drag_id,
                window_gen,
                home_frame,
                drag_start_origin,
                start_mouse,
                preview: RefCell::new(Some(preview)),
            });
            unsafe { msg_send![super(this), init] }
        }
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragOutcome {
    Cancelled,
    Dropped,
}

#[cfg(any(target_os = "macos", test))]
fn drag_outcome_for_operation(operation_bits: usize) -> DragOutcome {
    if operation_bits == 0 {
        DragOutcome::Cancelled
    } else {
        DragOutcome::Dropped
    }
}

#[cfg(any(target_os = "macos", test))]
fn window_origin_for_drag(
    start_origin: (f64, f64),
    start_mouse: (f64, f64),
    current_mouse: (f64, f64),
) -> (f64, f64) {
    (
        start_origin.0 + (current_mouse.0 - start_mouse.0),
        start_origin.1 + (current_mouse.1 - start_mouse.1),
    )
}

#[cfg(any(target_os = "macos", test))]
fn left_mouse_button_is_pressed(pressed_buttons: usize) -> bool {
    (pressed_buttons & 1) != 0
}

#[cfg(any(target_os = "macos", test))]
fn matches_feedback_drag_event(
    is_left_down_or_dragged: bool,
    event_window_number: isize,
    target_window_number: isize,
) -> bool {
    is_left_down_or_dragged && event_window_number == target_window_number
}

#[cfg(target_os = "macos")]
fn feedback_drag_is_current(drag_id: u64, window_gen: u64) -> bool {
    ACTIVE_FEEDBACK_DRAG_ID.with(|slot| slot.get() == Some(drag_id))
        && FEEDBACK_WINDOW_GEN.with(|slot| slot.get() == window_gen)
}

#[cfg(target_os = "macos")]
thread_local! {
    /// Keeps each drag source and preview file alive until AppKit reports its end.
    static FILE_DRAG_SOURCES: std::cell::RefCell<std::collections::HashMap<u64, objc2::rc::Retained<file_drag::FileDragSource>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static FEEDBACK_WINDOW_NUMBER: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
    static ACTIVE_FEEDBACK_DRAG_ID: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static FEEDBACK_WINDOW_GEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static FEEDBACK_HOME_FRAME: std::cell::Cell<Option<objc2_foundation::NSRect>> =
        const { std::cell::Cell::new(None) };
    static FEEDBACK_DRAG_EVENT: std::cell::RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSEvent>>> =
        const { std::cell::RefCell::new(None) };
    static FEEDBACK_EVENT_MONITOR: std::cell::RefCell<Option<objc2::rc::Retained<objc2::runtime::AnyObject>>> =
        const { std::cell::RefCell::new(None) };
    static FEEDBACK_NEEDS_MOUSE_UP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Find the nested `WKWebView` inside a Tauri window's content view.
#[cfg(target_os = "macos")]
fn find_wk_webview(
    content_view: objc2::rc::Retained<objc2_app_kit::NSView>,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSView>> {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, Bool};

    let wk_cls = AnyClass::get(c"WKWebView")?;
    let mut stack = vec![content_view];
    while let Some(view) = stack.pop() {
        let is_wk: Bool = unsafe { msg_send![&*view, isKindOfClass: wk_cls] };
        if is_wk.as_bool() {
            return Some(view);
        }
        let subviews = view.subviews();
        for i in 0..subviews.count() {
            stack.push(subviews.objectAtIndex(i));
        }
    }
    None
}

/// Deliver a matching synthetic `LeftMouseUp` off-card to `WKWebView` after a
/// native `NSDraggingSession` consumes the real mouse-up event. Without this,
/// WebKit keeps pointer `1` marked pressed, causing the next press to emit
/// `pointermove` instead of `pointerdown` and fall back to opening the editor.
#[cfg(target_os = "macos")]
fn release_webview_mouse_press(win: &objc2_app_kit::NSWindow) {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;

    if !FEEDBACK_NEEDS_MOUSE_UP.with(|slot| slot.replace(false)) {
        return;
    }
    let Some(content_view) = win.contentView() else {
        return;
    };
    let Some(webview) = find_wk_webview(content_view) else {
        return;
    };
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::LeftMouseUp,
        NSPoint::new(-1.0, -1.0),
        NSEventModifierFlags::empty(),
        0.0,
        win.windowNumber(),
        None,
        0,
        1,
        0.0,
    );
    if let Some(event) = event {
        webview.mouseUp(&event);
    }
}

/// Begin dragging `path` from `window`, moving the whole preview window with the pointer.
/// Must run on the main thread.
#[cfg(target_os = "macos")]
pub fn start_file_drag(
    app: &tauri::AppHandle,
    window: &tauri::WebviewWindow,
    feedback_id: u64,
    drag_id: u64,
    preview: crate::core::capture::PreviewDragLease,
) -> Result<(), String> {
    use objc2::runtime::ProtocolObject;
    use objc2::{AllocAnyThread, MainThreadMarker};
    use objc2_app_kit::{
        NSApplication, NSDraggingItem, NSEvent, NSEventType, NSImage, NSWindow,
    };
    use objc2_foundation::{NSArray, NSData, NSPoint, NSRect, NSSize, NSString, NSURL};

    const TRANSPARENT_PNG_1X1: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 0, 2, 0, 0, 5, 0,
        1, 122, 94, 171, 63, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    let mtm = MainThreadMarker::new().ok_or("file drag must start on the main thread")?;
    if !left_mouse_button_is_pressed(NSEvent::pressedMouseButtons()) {
        return Err("left mouse button already released".to_string());
    }

    let ns_win = window.ns_window().map_err(|e| e.to_string())? as *mut NSWindow;
    let win: &NSWindow = unsafe { &*ns_win };
    let win_num = win.windowNumber();
    FEEDBACK_WINDOW_NUMBER.with(|slot| slot.set(Some(win_num)));
    let view = win.contentView().ok_or("feedback window has no content view")?;

    let is_drag_event = |ev: &NSEvent| {
        matches!(
            ev.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        )
    };
    let current = NSApplication::sharedApplication(mtm)
        .currentEvent()
        .filter(|ev| matches_feedback_drag_event(is_drag_event(ev), ev.windowNumber(), win_num));
    let event = current
        .or_else(|| {
            FEEDBACK_DRAG_EVENT.with(|slot| {
                slot.borrow().as_ref().and_then(|ev| {
                    matches_feedback_drag_event(is_drag_event(ev), ev.windowNumber(), win_num)
                        .then(|| ev.clone())
                })
            })
        })
        .ok_or("no active mouse drag event for feedback window")?;

    let path = NSString::from_str(&preview.path().to_string_lossy());
    let url = NSURL::fileURLWithPath(&path);
    let transparent_data = NSData::with_bytes(TRANSPARENT_PNG_1X1);
    let image = NSImage::initWithData(NSImage::alloc(), &transparent_data)
        .ok_or("failed to create transparent drag proxy image")?;
    let at = view.convertPoint_fromView(event.locationInWindow(), None);
    let frame = NSRect::new(NSPoint::new(at.x, at.y), NSSize::new(1.0, 1.0));

    let item = NSDraggingItem::initWithPasteboardWriter(
        NSDraggingItem::alloc(),
        ProtocolObject::from_ref(&*url),
    );
    unsafe { item.setDraggingFrame_contents(frame, Some(&image)) };

    let drag_start_frame = win.frame();
    let home_frame = FEEDBACK_HOME_FRAME.with(|slot| {
        let home = slot.get().unwrap_or(drag_start_frame);
        slot.set(Some(home));
        home
    });
    let start_mouse = NSEvent::mouseLocation();
    let window_gen = FEEDBACK_WINDOW_GEN.with(|slot| slot.get());
    ACTIVE_FEEDBACK_DRAG_ID.with(|slot| slot.set(Some(drag_id)));

    let source = file_drag::FileDragSource::new(
        app.clone(),
        feedback_id,
        drag_id,
        window_gen,
        home_frame,
        drag_start_frame.origin,
        start_mouse,
        preview,
        mtm,
    );
    FILE_DRAG_SOURCES.with(|sources| {
        sources.borrow_mut().insert(drag_id, source.clone());
    });
    FEEDBACK_NEEDS_MOUSE_UP.with(|slot| slot.set(true));
    let session = view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&[item]),
        &event,
        ProtocolObject::from_ref(&*source),
    );
    session.setAnimatesToStartingPositionsOnCancelOrFail(false);
    FEEDBACK_DRAG_EVENT.with(|slot| *slot.borrow_mut() = None);
    Ok(())
}

/// Elevate an overlay window above the macOS Menu Bar and Dock (NSScreenSaverWindowLevel)
/// and align it exactly to `rect` in top-left virtual points. Must run on the main thread.
#[cfg(target_os = "macos")]
pub fn elevate_overlay_window_for_rect(
    window: &tauri::WebviewWindow,
    rect: LogicalRect,
    primary_height: f64,
) {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    if let Ok(ns_win_ptr) = window.ns_window() {
        let ns_win = ns_win_ptr as *mut NSWindow;
        unsafe {
            let win: &NSWindow = &*ns_win;
            win.setStyleMask(NSWindowStyleMask::from_bits_truncate(0));
            win.setLevel(1000);
            win.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );
            let (x, y, w, h) = virtual_rect_to_macos_frame(rect, primary_height);
            win.setFrame_display(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)), true);
        }
    }
}

/// Elevate the overlay window above the macOS Menu Bar and Dock (NSScreenSaverWindowLevel)
/// so dragging selection boxes across the menu bar and dock receives pointer events.
#[cfg(target_os = "macos")]
pub fn elevate_overlay_window(window: &tauri::WebviewWindow) {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask};

    if let Ok(ns_win_ptr) = window.ns_window() {
        let ns_win = ns_win_ptr as *mut NSWindow;
        unsafe {
            let win: &NSWindow = &*ns_win;
            win.setStyleMask(NSWindowStyleMask::from_bits_truncate(0));
            win.setLevel(1000);
            win.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
            );

            if let Some(mtm) = MainThreadMarker::new() {
                let screens = NSScreen::screens(mtm);
                let n = screens.count();
                let idx = LAST_ACTIVE
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .map(|s| (s.display as usize).saturating_sub(1))
                    .unwrap_or(0);
                if n > 0 {
                    let screen = screens.objectAtIndex(idx.min(n - 1));
                    win.setFrame_display(screen.frame(), true);
                } else if let Some(main_screen) = NSScreen::mainScreen(mtm) {
                    // No NSScreen::screens entries (headless); last resort.
                    win.setFrame_display(main_screen.frame(), true);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[link(name = "Vision", kind = "framework")]
extern "C" {}

/// Extract text from an image file using macOS Vision framework (VNRecognizeTextRequest).
///
/// The default request reads Latin scripts, Vietnamese included, but returns
/// nothing for scripts such as Japanese or Korean. Language detection reads
/// those, yet turns short Vietnamese into Thai, so it only runs as a fallback.
#[cfg(target_os = "macos")]
pub fn extract_text_from_image_path(path: &Path) -> Result<String, String> {
    recognize_blocks(path).map(crate::recognition::plain)
}

#[cfg(target_os = "macos")]
pub fn recognize_blocks(path: &Path) -> Result<Vec<crate::recognition::Block>, String> {
    let lines = recognize_text(path, false)?;
    if lines.iter().any(|b| !b.text.trim().is_empty()) { return Ok(lines); }
    recognize_text(path, true)
}

#[cfg(target_os = "macos")]
fn recognize_text(path: &Path, detect_language: bool) -> Result<Vec<crate::recognition::Block>, String> {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{class, msg_send, sel};
    use std::ffi::{CStr, CString};

    let path_str = path.to_str().ok_or_else(|| "invalid image path".to_string())?;
    let path_c = CString::new(path_str).map_err(|e| e.to_string())?;

    autoreleasepool(|_| unsafe {
        let cls_nsstring = class!(NSString);
        let cls_nsurl = class!(NSURL);
        let cls_nsdict = class!(NSDictionary);
        let cls_nsarray = class!(NSArray);
        let cls_handler = AnyClass::get(c"VNImageRequestHandler")
            .ok_or_else(|| "VNImageRequestHandler class not found".to_string())?;
        let cls_request = AnyClass::get(c"VNRecognizeTextRequest")
            .ok_or_else(|| "VNRecognizeTextRequest class not found".to_string())?;

        let path_nsstring: *mut AnyObject = msg_send![cls_nsstring, stringWithUTF8String: path_c.as_ptr()];
        let url: *mut AnyObject = msg_send![cls_nsurl, fileURLWithPath: path_nsstring];
        let empty_dict: *mut AnyObject = msg_send![cls_nsdict, dictionary];

        let req_alloc: *mut AnyObject = msg_send![cls_request, alloc];
        let req_raw: *mut AnyObject = msg_send![req_alloc, init];
        let req: Retained<AnyObject> = Retained::from_raw(req_raw)
            .ok_or_else(|| "failed to init VNRecognizeTextRequest".to_string())?;

        // 0 = VNRequestTextRecognitionLevelAccurate
        let _: () = msg_send![&*req, setRecognitionLevel: 0isize];
        let _: () = msg_send![&*req, setUsesLanguageCorrection: Bool::YES];

        if detect_language {
            // Language detection needs macOS 13; older systems have no fallback.
            let detects: Bool =
                msg_send![&*req, respondsToSelector: sel!(setAutomaticallyDetectsLanguage:)];
            if !detects.as_bool() {
                return Ok(Vec::new());
            }
            let _: () = msg_send![&*req, setAutomaticallyDetectsLanguage: Bool::YES];
        }

        let req_array: *mut AnyObject = msg_send![cls_nsarray, arrayWithObject: &*req];
        let handler_alloc: *mut AnyObject = msg_send![cls_handler, alloc];
        let handler: Retained<AnyObject> = Retained::from_raw(msg_send![
            handler_alloc, initWithURL: url, options: empty_dict
        ])
        .ok_or_else(|| "failed to init VNImageRequestHandler".to_string())?;

        let mut error: *mut AnyObject = std::ptr::null_mut();
        let success: Bool = msg_send![&*handler, performRequests: req_array, error: &mut error];

        if !success.as_bool() {
            return Err("Failed to perform Vision OCR text recognition".to_string());
        }

        let results: *mut AnyObject = msg_send![&*req, results];
        if results.is_null() {
            return Ok(Vec::new());
        }

        let count: usize = msg_send![results, count];
        let mut extracted = Vec::new();

        for i in 0..count {
            let obs: *mut AnyObject = msg_send![results, objectAtIndex: i];
            let candidates: *mut AnyObject = msg_send![obs, topCandidates: 1usize];
            let cand_count: usize = msg_send![candidates, count];
            if cand_count > 0 {
                let candidate: *mut AnyObject = msg_send![candidates, objectAtIndex: 0usize];
                let text_ns: *mut AnyObject = msg_send![candidate, string];
                let utf8: *const std::ffi::c_char = msg_send![text_ns, UTF8String];
                if !utf8.is_null() {
                    let s = CStr::from_ptr(utf8).to_string_lossy().into_owned();
                    let rect: objc2_foundation::NSRect = msg_send![obs, boundingBox];
                    extracted.push(crate::recognition::Block {
                        text:s, x:rect.origin.x, y:1.0 - rect.origin.y - rect.size.height,
                        width:rect.size.width, height:rect.size.height, qr:false,
                    });
                }
            }
        }

        Ok(extracted)
    })
}

#[cfg(target_os = "macos")]
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex};

/// One installed double-tap gesture monitor set: FlagsChanged + KeyDown/mouse,
/// each as a global *and* a local NSEvent monitor, plus the modifier kind it
/// watches.
///
/// Global-only is deaf while EiSen is the active app (Apple: global monitors
/// only see events sent to *other* applications). After the overlay
/// `set_focus()` then `hide()`, the hidden overlay stays key — Option taps
/// never reach a global-only install until the user clicks another app.
#[cfg(target_os = "macos")]
pub struct ActiveMonitor {
    pub kind: crate::core::double_tap::ModifierKind,
    pub flags_global: Retained<AnyObject>,
    pub flags_local: Retained<AnyObject>,
    pub keys_global: Retained<AnyObject>,
    pub keys_local: Retained<AnyObject>,
}

#[cfg(target_os = "macos")]
impl ActiveMonitor {
    fn uninstall(self) {
        use objc2_app_kit::NSEvent;
        unsafe {
            NSEvent::removeMonitor(&self.flags_global);
            NSEvent::removeMonitor(&self.flags_local);
            NSEvent::removeMonitor(&self.keys_global);
            NSEvent::removeMonitor(&self.keys_local);
        }
    }
}

/// Process to hand focus back to once the overlay or editor is gone; 0 when
/// EiSen itself was frontmost, so one of its own windows keeps the focus.
#[cfg(target_os = "macos")]
static PREVIOUS_APP_PID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

#[cfg(any(target_os = "macos", test))]
fn previous_app_pid(frontmost: Option<i32>, own: i32) -> i32 {
    frontmost.filter(|pid| *pid != own).unwrap_or(0)
}

/// Remember the app the user is in. Call before the overlay takes focus.
#[cfg(target_os = "macos")]
pub fn remember_previous_app() {
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};

    let frontmost = NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier());
    let own = NSRunningApplication::currentApplication().processIdentifier();
    PREVIOUS_APP_PID.store(
        previous_app_pid(frontmost, own),
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// Give focus back to the remembered app. Overlay `hide()` leaves EiSen
/// Accessory-active with an invisible key window, and `deactivate` alone leaves
/// that app's windows inactive until the user clicks. Falls back to `deactivate`
/// when the app has quit or EiSen was frontmost. Must run on the main thread.
#[cfg(target_os = "macos")]
pub fn restore_previous_app() {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let ns_app: Retained<NSApplication> = NSApplication::sharedApplication(mtm);
    let pid = PREVIOUS_APP_PID.load(std::sync::atomic::Ordering::SeqCst);
    let previous = (pid != 0)
        .then(|| NSRunningApplication::runningApplicationWithProcessIdentifier(pid))
        .flatten();
    let Some(previous) = previous else {
        ns_app.deactivate();
        return;
    };
    unsafe {
        // macOS 14 only honors an activation the active app has yielded.
        let ns_app_obj: &AnyObject = &ns_app;
        let can_yield: Bool =
            msg_send![ns_app_obj, respondsToSelector: sel!(yieldActivationToApplication:)];
        if can_yield.as_bool() {
            let _: () = msg_send![ns_app_obj, yieldActivationToApplication: &*previous];
        }
    }
    previous.activateWithOptions(NSApplicationActivationOptions::empty());
}

/// All live NSEvent gesture-monitor token pairs. `Retained<AnyObject>` is
/// !Send/!Sync; this wrapper is sound because EVERY access — install, remove,
/// drop — happens inside a `run_on_main_thread` closure (monitors are
/// main-thread objects).
#[cfg(target_os = "macos")]
pub struct MonitorRegistry(std::sync::Mutex<Vec<ActiveMonitor>>);

#[cfg(target_os = "macos")]
impl MonitorRegistry {
    pub fn new() -> Self {
        Self(std::sync::Mutex::new(Vec::new()))
    }

    /// Poison-safe lock (exemplar style from core/capture.rs).
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<ActiveMonitor>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(target_os = "macos")]
impl Default for MonitorRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// SAFETY: `Retained<AnyObject>` monitor tokens are main-thread objects, but
// every read, write and drop of the guarded Vec happens inside a
// `run_on_main_thread` closure (see `apply_monitor_action`), so no token ever
// crosses a thread boundary. The `Arc<Mutex<..>>` wrapper only shuttles the
// registry handle across the scheduling boundary; the tokens stay put.
#[cfg(target_os = "macos")]
unsafe impl Send for MonitorRegistry {}
#[cfg(target_os = "macos")]
unsafe impl Sync for MonitorRegistry {}

/// Install global + local FlagsChanged and KeyDown/mouse monitors sharing one
/// state machine. Must run on the main thread.
#[cfg(target_os = "macos")]
fn install_monitor(
    app: tauri::AppHandle,
    target: crate::core::double_tap::ModifierKind,
) -> Result<ActiveMonitor, String> {
    use crate::core::capture;
    use crate::core::double_tap::ModifierStateMachine;
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
    use std::ptr::NonNull;
    use std::time::Instant;

    let state = Arc::new(Mutex::new(ModifierStateMachine::new(target)));

    let consider_flags = {
        let state = Arc::clone(&state);
        let app_handle = app.clone();
        move |event: NonNull<NSEvent>| {
            let evt = unsafe { event.as_ref() };
            let flags = evt.modifierFlags();
            let now = Instant::now();
            let is_option = flags.contains(NSEventModifierFlags::Option);
            let is_shift = flags.contains(NSEventModifierFlags::Shift);
            let triggered = match target {
                crate::core::double_tap::ModifierKind::OptionKey => {
                    let mut sm = state.lock().unwrap_or_else(|e| e.into_inner());
                    sm.on_modifier_event(
                        crate::core::double_tap::ModifierKind::OptionKey,
                        is_option,
                        now,
                    )
                }
                crate::core::double_tap::ModifierKind::ShiftKey => {
                    let mut sm = state.lock().unwrap_or_else(|e| e.into_inner());
                    sm.on_modifier_event(
                        crate::core::double_tap::ModifierKind::ShiftKey,
                        is_shift,
                        now,
                    )
                }
                _ => false,
            };
            if triggered {
                eprintln!("[eisen] double-tap modifier detected — launching capture!");
                let app_handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = capture::begin_capture(&app_handle);
                });
            }
        }
    };
    let consider_flags_global = consider_flags.clone();
    let consider_flags_local = consider_flags;

    let mask_flags = NSEventMask::FlagsChanged;
    let block_flags_global = RcBlock::new(move |event: NonNull<NSEvent>| {
        consider_flags_global(event);
    });
    let flags_global =
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask_flags, &block_flags_global)
            .ok_or_else(|| "failed to install FlagsChanged global event monitor".to_string())?;

    let block_flags_local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        consider_flags_local(event);
        // Continue dispatch: swallowing Option would break focused EiSen windows.
        event.as_ptr()
    });
    // SAFETY: the handler returns the same event pointer it received.
    let flags_local = match unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask_flags, &block_flags_local)
    } {
        Some(token) => token,
        None => {
            unsafe { NSEvent::removeMonitor(&flags_global) };
            return Err("failed to install FlagsChanged local event monitor".to_string());
        }
    };

    let mask_keys = NSEventMask::KeyDown | NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    let state_keys_global = Arc::clone(&state);
    let block_keys_global = RcBlock::new(move |_event: NonNull<NSEvent>| {
        let mut sm = state_keys_global.lock().unwrap_or_else(|e| e.into_inner());
        sm.on_other_key_down();
    });
    let keys_global =
        match NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask_keys, &block_keys_global) {
            Some(token) => token,
            None => {
                unsafe {
                    NSEvent::removeMonitor(&flags_global);
                    NSEvent::removeMonitor(&flags_local);
                }
                return Err("failed to install KeyDown global event monitor".to_string());
            }
        };

    let state_keys_local = Arc::clone(&state);
    let block_keys_local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        let mut sm = state_keys_local.lock().unwrap_or_else(|e| e.into_inner());
        sm.on_other_key_down();
        event.as_ptr()
    });
    // SAFETY: the handler returns the same event pointer it received.
    let keys_local = match unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask_keys, &block_keys_local)
    } {
        Some(token) => token,
        None => {
            unsafe {
                NSEvent::removeMonitor(&flags_global);
                NSEvent::removeMonitor(&flags_local);
                NSEvent::removeMonitor(&keys_global);
            }
            return Err("failed to install KeyDown local event monitor".to_string());
        }
    };

    Ok(ActiveMonitor {
        kind: target,
        flags_global,
        flags_local,
        keys_global,
        keys_local,
    })
}

/// Apply a preset-transition decision to the gesture monitors. Safe to call
/// from any thread: all install/remove work runs inside a
/// `run_on_main_thread` closure because AppKit monitor objects must be created
/// and removed on the main thread (`save_config` runs on a Tauri command
/// thread).
///
/// Ordering note: for `Add`/`Replace` the NEW pair is installed BEFORE the old
/// tokens are removed, so a failed install leaves the previous gesture working
/// instead of leaving the app gesture-less.
#[cfg(target_os = "macos")]
pub fn apply_monitor_action(
    app: &tauri::AppHandle,
    registry: &std::sync::Arc<std::sync::Mutex<MonitorRegistry>>,
    action: crate::core::hotkey::MonitorAction,
) {
    use crate::core::hotkey::MonitorAction;

    let scheduler = app.clone();
    let app_handle = app.clone();
    let registry = std::sync::Arc::clone(registry);
    let scheduled =
        scheduler.run_on_main_thread(move || {
            let registry = registry.lock().unwrap_or_else(|e| e.into_inner());
            let mut monitors = registry.lock();

            match action {
                // Add and Replace share one path: install new first, then
                // retire every pre-existing entry (a no-op drain for Add).
                MonitorAction::Add(kind) | MonitorAction::Replace(kind) => {
                    match install_monitor(app_handle, kind) {
                        Ok(monitor) => {
                            let retired = std::mem::take(&mut *monitors);
                            monitors.push(monitor);
                            for m in retired {
                                m.uninstall();
                            }
                        }
                        Err(e) => {
                            eprintln!(
                                "[eisen] gesture monitor install failed, keeping existing monitors: {e}"
                            );
                        }
                    }
                }
                MonitorAction::RemoveAll => {
                    let retired = std::mem::take(&mut *monitors);
                    for m in retired {
                        m.uninstall();
                    }
                }
            }
        });
    if let Err(e) = scheduled {
        eprintln!("[eisen] failed to schedule gesture monitor update on main thread: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        drag_outcome_for_operation, left_mouse_button_is_pressed, macos_point_to_virtual,
        macos_screen_to_virtual_rect, matches_feedback_drag_event, screen_index_containing,
        virtual_rect_to_macos_frame, window_origin_for_drag, DragOutcome,
    };
    use crate::domain::region::LogicalRect;

    #[test]
    fn appkit_screen_and_point_convert_cleanly_across_negative_and_offset_monitors() {
        let primary_h = 982.0;
        // Primary display
        let primary = macos_screen_to_virtual_rect((0.0, 0.0, 1512.0, 982.0), primary_h);
        assert_eq!(
            primary,
            LogicalRect {
                left: 0.0,
                top: 0.0,
                width: 1512.0,
                height: 982.0,
            }
        );

        // Taller monitor placed to the left, bottom-aligned with primary
        let left_frame = (-1920.0, 0.0, 1920.0, 1080.0);
        let left_v = macos_screen_to_virtual_rect(left_frame, primary_h);
        assert_eq!(
            left_v,
            LogicalRect {
                left: -1920.0,
                top: -98.0,
                width: 1920.0,
                height: 1080.0,
            }
        );
        assert_eq!(virtual_rect_to_macos_frame(left_v, primary_h), left_frame);

        // Monitor stacked directly above primary
        let top_frame = (0.0, 982.0, 1440.0, 900.0);
        let top_v = macos_screen_to_virtual_rect(top_frame, primary_h);
        assert_eq!(
            top_v,
            LogicalRect {
                left: 0.0,
                top: -900.0,
                width: 1440.0,
                height: 900.0,
            }
        );
        assert_eq!(virtual_rect_to_macos_frame(top_v, primary_h), top_frame);

        // Point round-trip
        assert_eq!(macos_point_to_virtual((0.0, 982.0), primary_h), (0.0, 0.0));
        assert_eq!(macos_point_to_virtual((-500.0, 540.0), primary_h), (-500.0, 442.0));
    }

    #[test]
    fn screen_index_containing_picks_the_second_of_two_disjoint_frames() {
        let frames = [(0.0, 0.0, 100.0, 100.0), (200.0, 0.0, 100.0, 100.0)];
        assert_eq!(screen_index_containing((250.0, 50.0), &frames), 1);
    }

    #[test]
    fn screen_index_containing_falls_back_to_zero_when_point_is_in_no_frame() {
        let frames = [(0.0, 0.0, 100.0, 100.0), (200.0, 0.0, 100.0, 100.0)];
        assert_eq!(screen_index_containing((150.0, 50.0), &frames), 0);
    }

    #[test]
    fn feedback_drag_requires_pressed_left_button_and_matching_window() {
        assert!(!left_mouse_button_is_pressed(0));
        assert!(left_mouse_button_is_pressed(1));
        assert!(!left_mouse_button_is_pressed(2));
        assert!(matches_feedback_drag_event(true, 42, 42));
        assert!(!matches_feedback_drag_event(false, 42, 42));
        assert!(!matches_feedback_drag_event(true, 41, 42));
    }

    #[test]
    fn window_origin_tracks_cursor_delta_without_jump() {
        assert_eq!(
            window_origin_for_drag((1000.0, 40.0), (1120.0, 95.0), (880.0, 320.0)),
            (760.0, 265.0)
        );
    }

    #[test]
    fn drag_outcome_distinguishes_cancelled_and_dropped_operations() {
        assert_eq!(drag_outcome_for_operation(0), DragOutcome::Cancelled);
        assert_eq!(drag_outcome_for_operation(1), DragOutcome::Dropped);
        assert_eq!(drag_outcome_for_operation(16), DragOutcome::Dropped);
    }
}




#[cfg(test)]
mod focus_tests {
    use super::previous_app_pid;

    #[test]
    fn remembers_another_app() {
        assert_eq!(previous_app_pid(Some(42), 7), 42);
    }

    #[test]
    fn keeps_focus_inside_eisen_when_it_was_frontmost() {
        assert_eq!(previous_app_pid(Some(7), 7), 0);
        assert_eq!(previous_app_pid(None, 7), 0);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod ocr_tests {
    use super::extract_text_from_image_path;
    use std::path::Path;

    fn ocr_fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        extract_text_from_image_path(&path).expect("OCR should run on the fixture")
    }

    #[test]
    fn keeps_short_vietnamese_on_the_default_request() {
        assert_eq!(ocr_fixture("ocr-vi-short.png"), "Đã lưu ảnh");
    }

    #[test]
    fn falls_back_to_language_detection_for_japanese() {
        assert!(ocr_fixture("ocr-ja.png").contains("東京"));
    }
}
