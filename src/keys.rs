//! Key presses for the measured app, and which app is in front.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use std::ptr::NonNull;

use objc2::runtime::AnyObject;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
use objc2_core_foundation::{CFRetained, CFString, CFType, CGPoint, CGSize};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGPreflightPostEventAccess, CGPreflightScreenCaptureAccess,
    CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowBounds,
    kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use crate::pump;

/// The key under A on US layouts: on any layout it types a visible letter.
pub const LETTER: u16 = 0;
/// Delete (backspace): erases the letter in a shell and in `cat`.
pub const BACKSPACE: u16 = 51;

/// Presses and releases a key in the app with the given pid, with no modifiers.
pub fn press(pid: i32, code: u16) {
    for down in [true, false] {
        let Some(event) = CGEvent::new_keyboard_event(None, code, down) else {
            return;
        };
        CGEvent::set_flags(Some(&event), CGEventFlags::empty());
        CGEvent::post_to_pid(pid, Some(&event));
    }
}

/// The pid of the app in front.
pub fn frontmost() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|a| a.processIdentifier())
}

/// Brings the app to the front: through Launch Services, as the Dock does, since macOS 14
/// lets an app that is not in front ask for activation but not take it. Launch Services
/// picks an app by its bundle, not by its pid, so with several instances of one bundle only
/// a direct request can reach the right one, and macOS may refuse it.
pub fn bring_front(pid: i32) -> Result<(), String> {
    if frontmost() == Some(pid) {
        return Ok(());
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or_else(|| format!("no app with pid {pid}"))?;
    let instances = app.bundleIdentifier().map_or(1, |id| {
        NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).count()
    });
    match app.bundleURL().and_then(|u| u.path()) {
        Some(path) if instances == 1 => {
            let status = Command::new("/usr/bin/open")
                .arg("-a")
                .arg(path.to_string())
                .status()
                .map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("open -a {path} failed"));
            }
        }
        _ => {
            app.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if frontmost() == Some(pid) {
            // Let the activation settle: the key window takes the next events.
            pump(Duration::from_millis(300));
            return Ok(());
        }
        pump(Duration::from_millis(20));
    }
    if instances > 1 {
        return Err(format!(
            "pid {pid} is one of {instances} instances of its app, and macOS did not bring it to the front: bring it to the front yourself, then run keylat again"
        ));
    }
    Err(format!("could not bring pid {pid} to the front"))
}

/// Whether macOS lets this process capture the screen and post key events. The grant
/// belongs to the app the command runs in (the terminal), not to keylat.
pub fn access() -> (bool, bool) {
    (
        CGPreflightScreenCaptureAccess(),
        CGPreflightPostEventAccess(),
    )
}

/// Asks macOS for the missing grants: it shows its own prompts or opens System Settings.
pub fn request_access() {
    let (screen, keys) = access();
    if !screen {
        objc2_core_graphics::CGRequestScreenCaptureAccess();
    }
    if !keys {
        objc2_core_graphics::CGRequestPostEventAccess();
    }
}

/// A window from the window list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Listed {
    pub owner: i64,
    pub layer: i64,
    pub number: u32,
    /// The frame in points, from the top left of the main display.
    pub frame: Frame,
}

/// A window frame in points: x, y of the top left corner, width, height.
pub type Frame = (f64, f64, f64, f64);

/// Whether two frames are the same window's, to within the rounding of either list.
pub fn same_frame(a: Frame, b: Frame) -> bool {
    let near = |p: f64, q: f64| (p - q).abs() <= 1.0;
    near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
}

/// The windows on screen, front to back.
fn on_screen_windows() -> Vec<Listed> {
    window_list(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements)
}

/// The windows in the list Core Graphics gives for these options.
fn window_list(options: CGWindowListOption) -> Vec<Listed> {
    let Some(list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
        return Vec::new();
    };
    // SAFETY: CFArray and NSArray are toll-free bridged; the window list holds one
    // CFDictionary (bridged to NSDictionary) per window.
    let list: &NSArray<NSDictionary<NSString, AnyObject>> =
        unsafe { &*(std::ptr::from_ref(&*list).cast()) };
    let key = |k: &objc2_core_foundation::CFString| -> &NSString {
        // SAFETY: CFString and NSString are toll-free bridged.
        unsafe { &*(std::ptr::from_ref(k).cast()) }
    };
    // SAFETY: reading Core Graphics' constant keys.
    let (owner, layer, number, bounds) = unsafe {
        (
            key(kCGWindowOwnerPID),
            key(kCGWindowLayer),
            key(kCGWindowNumber),
            key(kCGWindowBounds),
        )
    };
    let number_at = |w: &NSDictionary<NSString, AnyObject>, k: &NSString| {
        w.objectForKey(k)?.downcast::<NSNumber>().ok()
    };
    list.iter()
        .filter_map(|w| {
            let b = w.objectForKey(bounds)?.downcast::<NSDictionary>().ok()?;
            // SAFETY: the bounds dictionary maps NSString keys to NSNumber values.
            let b: &NSDictionary<NSString, AnyObject> =
                unsafe { &*(std::ptr::from_ref(&*b).cast()) };
            let side =
                |name: &str| number_at(b, &NSString::from_str(name)).map(|n| n.doubleValue());
            Some(Listed {
                owner: number_at(&w, owner)?.longLongValue(),
                layer: number_at(&w, layer)?.longLongValue(),
                number: number_at(&w, number)?.longLongValue() as u32,
                frame: (side("X")?, side("Y")?, side("Width")?, side("Height")?),
            })
        })
        .collect()
}

/// The app's focused window: the one its key presses go to, as Accessibility reports it,
/// found in the list of windows on screen by its frame. The order of windows on screen is no
/// guide: an app also owns small windows above its own, such as the input source indicator
/// that appears as one types, and since macOS 26 the menu bar on every display.
pub fn front_window(pid: i32) -> Option<u32> {
    let focused = focused_frame(pid)?;
    on_screen_windows()
        .into_iter()
        .find(|w| w.owner == i64::from(pid) && w.layer == 0 && same_frame(w.frame, focused))
        .map(|w| w.number)
}

/// The frame of the app's focused window through Accessibility.
fn focused_frame(pid: i32) -> Option<Frame> {
    // SAFETY: creating an Accessibility reference to an app has no preconditions.
    let app = unsafe { AXUIElement::new_application(pid) };
    let window = attribute(&app, "AXFocusedWindow")?
        .downcast::<AXUIElement>()
        .ok()?;
    let position = attribute(&window, "AXPosition")?
        .downcast::<AXValue>()
        .ok()?;
    let size = attribute(&window, "AXSize")?.downcast::<AXValue>().ok()?;
    let mut p = CGPoint::new(0.0, 0.0);
    let mut s = CGSize::new(0.0, 0.0);
    // SAFETY: each pointer is to a live value of the type named.
    let read = unsafe {
        position.value(AXValueType::CGPoint, NonNull::from(&mut p).cast())
            && size.value(AXValueType::CGSize, NonNull::from(&mut s).cast())
    };
    read.then_some((p.x, p.y, s.width, s.height))
}

/// An Accessibility attribute of an element.
fn attribute(element: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: the out-pointer is to a live, null-initialised reference.
    let error = unsafe {
        element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
    };
    if error != AXError::Success {
        return None;
    }
    // SAFETY: on success the value is a +1 reference we now own.
    NonNull::new(value.cast_mut()).map(|v| unsafe { CFRetained::from_raw(v) })
}

/// Whether the window still exists, on screen or not. The list of all windows holds hidden
/// and minimized ones too, and loses a window when it closes; asking for the one window
/// (OptionIncludingWindow) answers nothing for a hidden one.
pub fn exists(window: u32) -> bool {
    window_list(CGWindowListOption::OptionAll)
        .iter()
        .any(|w| w.number == window)
}

/// Whether the window is on screen now: not on another desktop, hidden or minimized.
pub fn on_screen(window: u32) -> bool {
    on_screen_windows().iter().any(|w| w.number == window)
}

/// Whether the process is keylat itself or one of its ancestors: the terminal keylat runs
/// in. Key presses for it would land in keylat's own input.
pub fn is_own(pid: i32) -> bool {
    let mut p = std::process::id() as i32;
    for _ in 0..64 {
        if p == pid {
            return true;
        }
        if p <= 1 {
            return false;
        }
        p = parent(p).unwrap_or(1);
    }
    false
}

/// The parent of a process. The short BSD info is readable for processes of other users too,
/// such as the root-owned `login` that Terminal starts shells through.
fn parent(pid: i32) -> Option<i32> {
    // SAFETY: proc_bsdshortinfo is plain data, valid when zeroed.
    let mut info: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as i32;
    // SAFETY: the buffer is a live proc_bsdshortinfo of the size passed.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (n == size).then_some(info.pbsi_ppid as i32)
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Makes Ctrl-C, SIGTERM and SIGHUP (the terminal closing) ask the run to stop, so that it
/// erases what it typed. Only a second Ctrl-C exits at once: closing a terminal can send
/// SIGHUP twice (the shell passes it on, and the kernel sends its own), and that must not
/// cut the erasing short.
pub fn catch_interrupt() {
    extern "C" fn on_signal(signal: libc::c_int) {
        if INTERRUPTED.swap(true, Ordering::SeqCst) && signal == libc::SIGINT {
            // SAFETY: _exit is async-signal-safe.
            unsafe { libc::_exit(130) };
        }
    }
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only touches an atomic and calls _exit, both async-signal-safe.
        unsafe { libc::signal(signal, on_signal as *const () as libc::sighandler_t) };
    }
}

/// Whether a stop was asked for.
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keylat_and_its_parents_are_its_own() {
        assert!(is_own(std::process::id() as i32));
        assert!(is_own(parent(std::process::id() as i32).unwrap()));
        assert!(!is_own(i32::MAX));
    }

    #[test]
    fn frames_match_to_within_a_point() {
        let a = (2912.0, 408.0, 640.0, 152.0);
        assert!(same_frame(a, a));
        assert!(same_frame(a, (2912.5, 407.5, 640.0, 152.0)));
        assert!(
            !same_frame(a, (2912.0, 414.0, 640.0, 20.0)),
            "a small window at the top"
        );
        assert!(!same_frame(a, (0.0, 0.0, 1728.0, 33.0)), "a menu bar");
    }

    #[test]
    fn the_parent_of_a_root_process_is_readable() {
        // launchd belongs to root, as does the login process between Terminal and its shell.
        assert_eq!(parent(1), Some(0));
    }

    #[test]
    fn a_second_ctrl_c_exits_at_once() {
        // The exit has to happen in a process of its own: this test runs itself again.
        if std::env::var_os("KEYLAT_SECOND_CTRL_C").is_some() {
            catch_interrupt();
            for _ in 0..2 {
                // SAFETY: raising a signal whose handler sets an atomic or calls _exit.
                unsafe { libc::raise(libc::SIGINT) };
            }
            std::process::exit(0);
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "keys::tests::a_second_ctrl_c_exits_at_once",
                "--exact",
                "--nocapture",
            ])
            .env("KEYLAT_SECOND_CTRL_C", "1")
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(130));
    }

    #[test]
    fn other_stop_signals_never_exit_at_once() {
        catch_interrupt();
        assert!(!interrupted());
        // Closing a terminal can send SIGHUP twice; SIGTERM may come twice too. Neither may
        // end keylat before it erased its letters: the test process lives on.
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGHUP, libc::SIGTERM] {
            // SAFETY: raising a signal whose handler only sets an atomic.
            unsafe { libc::raise(signal) };
            assert!(interrupted());
        }
        INTERRUPTED.store(false, Ordering::SeqCst);
    }
}
