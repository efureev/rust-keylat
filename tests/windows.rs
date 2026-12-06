//! The window checks against the real window server, on the main thread: a window that is
//! only off screen still exists; a closed one does not. The window is 10×10 points, fully
//! transparent and far outside every screen.

use std::time::{Duration, Instant};

use keylat::keys::{exists, on_screen};
use keylat::pump;
use objc2::rc::autoreleasepool;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize};

/// Runs the run loop until the window server agrees, at most 3 s: it applies window changes
/// on its own time.
fn until(what: &str, test: impl Fn() -> bool) {
    let start = Instant::now();
    while !test() {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "{what}: not after 3 s"
        );
        pump(Duration::from_millis(10));
    }
}

fn main() {
    let mtm = MainThreadMarker::new().expect("harness = false runs tests on the main thread");
    let _ = NSApplication::sharedApplication(mtm);
    let number = autoreleasepool(|_| {
        let rect = NSRect::new(NSPoint::new(-30000.0, -30000.0), NSSize::new(10.0, 10.0));
        // SAFETY: a plain initializer; the window is closed below.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the window is kept alive here until it is closed.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setAlphaValue(0.0);
        window.orderFrontRegardless();
        let number = window.windowNumber() as u32;
        until("a window ordered in is on screen", || on_screen(number));
        assert!(exists(number), "a window on screen exists");

        window.orderOut(None);
        until("a window ordered out is off screen", || !on_screen(number));
        assert!(
            exists(number),
            "a window off screen still exists: it is not closed"
        );
        println!("test a_window_off_screen_still_exists ... ok");

        window.close();
        number
    });
    until("a closed window does not exist", || !exists(number));
    println!("test a_closed_window_does_not_exist ... ok");
}
