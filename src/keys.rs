//! Key presses for the measured app, and which app is in front.

use std::process::Command;
use std::time::{Duration, Instant};

use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGPreflightPostEventAccess, CGPreflightScreenCaptureAccess,
};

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
/// lets an app that is not in front ask for activation but not take it.
pub fn bring_front(pid: i32) -> Result<(), String> {
    if frontmost() == Some(pid) {
        return Ok(());
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .ok_or_else(|| format!("no app with pid {pid}"))?;
    match app.bundleURL().and_then(|u| u.path()) {
        Some(path) => {
            Command::new("/usr/bin/open")
                .arg("-a")
                .arg(path.to_string())
                .status()
                .map_err(|e| e.to_string())?;
        }
        None => {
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
