//! keylat: keyboard-to-screen latency of a macOS window.

use std::io::Write;

use keylat::cli::{self, App, Command};
use keylat::{bait, keys, measure, output, stats};

/// How far the self-test's measured delay may be from the bait's. A frame at 120 Hz is
/// 8.3 ms; presses at random points of the refresh cycle average the frame steps out, so
/// the means agree far closer than a frame.
const TOLERANCE: f64 = 3.0;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            note(&format!("{e}\n"));
            let _ = std::io::stderr().write_all(cli::USAGE.as_bytes());
            std::process::exit(2)
        }
    };
    if let Err(e) = run(command) {
        note(&e);
        std::process::exit(if keys::interrupted() { 130 } else { 1 });
    }
}

fn run(command: Command) -> Result<(), String> {
    // Before anything is typed: a stop request must lead to erasing, not to an exit that
    // leaves the letters behind.
    if matches!(command, Command::Measure { .. } | Command::Selftest { .. }) {
        keys::catch_interrupt();
    }
    let log = &mut |m: &str| note(m);
    match command {
        Command::Check { request } => {
            if request {
                keys::request_access();
            }
            let (screen, keys) = keys::access();
            out(&format!("Screen Recording: {}\n", yes(screen)));
            out(&format!("Accessibility (post key events): {}\n", yes(keys)));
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
                out(&format!("{}\n", output::json(&report)));
            } else {
                out(&output::summary(&report));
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
                out(&output::summary(&report));
                means.push(
                    stats::summarize(&report.samples.latency)
                        .ok_or("no samples")?
                        .mean,
                );
            }
            let seen = means[1] - means[0];
            out(&format!(
                "delay {delay} ms, measured {seen:.1} ms (tolerance {TOLERANCE} ms)\n"
            ));
            if (seen - delay).abs() > TOLERANCE {
                return Err(format!(
                    "selftest failed: the delay of {delay} ms measured as {seen:.1} ms"
                ));
            }
            out("selftest passed\n");
            Ok(())
        }
    }
}

/// Writes to standard output. A closed terminal is no reason to panic: the run has to
/// finish erasing what it typed.
fn out(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

/// Writes a line to standard error, for the same reason without panicking.
fn note(text: &str) {
    let _ = writeln!(std::io::stderr(), "keylat: {text}");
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
