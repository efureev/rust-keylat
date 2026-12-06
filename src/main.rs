//! keylat: keyboard-to-screen latency of a macOS window.

mod bait;
mod capture;
mod cli;
mod clock;
mod keys;
mod measure;
mod output;
mod stats;

use std::time::{Duration, Instant};

use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};

use crate::cli::{App, Command};

/// How far the self-test's measured delay may be from the bait's. A frame at 120 Hz is
/// 8.3 ms; presses at random points of the refresh cycle average the frame steps out, so
/// the means agree far closer than a frame.
const TOLERANCE: f64 = 3.0;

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("keylat: {e}\n");
            eprint!("{}", cli::USAGE);
            std::process::exit(2)
        }
    };
    if let Err(e) = run(command) {
        eprintln!("keylat: {e}");
        std::process::exit(1);
    }
}

fn run(command: Command) -> Result<(), String> {
    let log = &mut |m: &str| eprintln!("keylat: {m}");
    match command {
        Command::Check { request } => {
            if request {
                keys::request_access();
            }
            let (screen, keys) = keys::access();
            println!("Screen Recording: {}", yes(screen));
            println!("Accessibility (post key events): {}", yes(keys));
            Ok(())
        }
        Command::Bait { delay, pid_file } => bait::run(delay, pid_file),
        Command::Measure {
            app,
            settings,
            json,
        } => {
            ready()?;
            let pid = match app {
                App::Pid(pid) => pid,
                App::Name(name) => measure::find_app(&name)?,
            };
            let report = measure::run(pid, &settings, log)?;
            if json {
                println!("{}", output::json(&report));
            } else {
                print!("{}", output::summary(&report));
            }
            Ok(())
        }
        Command::Selftest { delay, settings } => {
            ready()?;
            let mut means = Vec::new();
            for d in [0.0, delay] {
                log(&format!("bait with {d} ms delay"));
                let bait = bait::launch(d)?;
                let report = measure::run(bait.pid, &settings, log)?;
                drop(bait);
                print!("{}", output::summary(&report));
                means.push(
                    stats::summarize(&report.samples.latency)
                        .ok_or("no samples")?
                        .mean,
                );
            }
            let seen = means[1] - means[0];
            println!("delay {delay} ms, measured {seen:.1} ms (tolerance {TOLERANCE} ms)");
            if (seen - delay).abs() > TOLERANCE {
                return Err(format!(
                    "selftest failed: the delay of {delay} ms measured as {seen:.1} ms"
                ));
            }
            println!("selftest passed");
            Ok(())
        }
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// Connects to the window server and checks both permissions.
fn ready() -> Result<(), String> {
    let mtm = objc2::MainThreadMarker::new().ok_or("keylat runs on the main thread")?;
    let _ = objc2_app_kit::NSApplication::sharedApplication(mtm);
    match keys::access() {
        (true, true) => Ok(()),
        (screen, keys) => Err(format!(
            "macOS does not allow it yet: Screen Recording {}, Accessibility {}; run keylat check --request",
            yes(screen),
            yes(keys),
        )),
    }
}
