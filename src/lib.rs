//! keylat: keyboard-to-screen latency of a macOS window. The binary is `src/main.rs`; the
//! modules are a library so that tests can reach them, including from the main thread.

pub mod bait;
pub mod capture;
pub mod cli;
pub mod clock;
pub mod keys;
pub mod measure;
pub mod output;
pub mod stats;

use std::time::{Duration, Instant};

use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};

/// Runs the main run loop for a while: AppKit state such as the app in front updates
/// through it.
pub fn pump(time: Duration) {
    let deadline = Instant::now() + time;
    let run_loop = NSRunLoop::currentRunLoop();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let until = NSDate::dateWithTimeIntervalSinceNow(left.as_secs_f64().min(0.002));
        // SAFETY: the default mode constant is a valid run loop mode.
        if !run_loop.runMode_beforeDate(unsafe { NSDefaultRunLoopMode }, &until) {
            std::thread::sleep(left.min(Duration::from_millis(1)));
        }
    }
}
