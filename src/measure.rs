//! One run: type letters into a window and time each from the key press to the first frame
//! on screen that shows a change on the typing row.
//!
//! The steps run against a [`Target`]: the live window ([`Live`]) or, in tests, a scripted
//! one, so the algorithm is tested without a screen.

use std::time::Duration;

use objc2::rc::Retained;
use objc2_screen_capture_kit::SCWindow;

use crate::capture::{Capture, Frame, Rect, windows};
use crate::{clock, keys, pump};

#[derive(Debug, PartialEq)]
pub struct Settings {
    /// Letters to time.
    pub samples: usize,
    /// Letters typed before timing starts: the first presses wake caches and clocks.
    pub warmup: usize,
    /// Letters on a line before they are erased again.
    pub line: usize,
}

/// What the presses gave.
#[derive(Debug, Default)]
pub struct Samples {
    /// Key press to the frame on screen, ms.
    pub latency: Vec<f64>,
    /// Key press to the frame reaching keylat, ms: latency plus the capture's own delay.
    pub arrival: Vec<f64>,
    /// Presses with no change on the typing row within a second.
    pub lost: usize,
}

pub struct Report {
    pub app: String,
    pub pid: i32,
    /// Window size in points.
    pub window: (f64, f64),
    pub scale: f64,
    pub samples: Samples,
}

/// The window keylat types into and watches.
pub trait Target {
    /// Host time, mach ticks: the clock of [`Frame::display`].
    fn now(&mut self) -> u64;
    fn ticks(&self, d: Duration) -> u64;
    fn ms(&self, ticks: i64) -> f64;
    /// Pixels per point of the frames.
    fn scale(&self) -> f64;
    fn press(&mut self, code: u16);
    /// Whether the measured app is still in front.
    fn in_front(&mut self) -> bool;
    /// The next frame, or None once host time reaches the deadline.
    fn frame(&mut self, deadline: u64) -> Option<Frame>;
    /// Drops the frames that have already arrived.
    fn drain(&mut self);
    /// Lets time pass.
    fn idle(&mut self, d: Duration);
}

pub const QUIET: Duration = Duration::from_millis(1500);
pub const TIMEOUT: Duration = Duration::from_secs(1);
const SETTLE: Duration = Duration::from_millis(40);
const ROW: Duration = Duration::from_millis(300);

/// Times the presses: the quiet check, the typing row, then the timed letters.
pub fn time_presses(
    t: &mut impl Target,
    s: &Settings,
    log: &mut dyn FnMut(&str),
) -> Result<Samples, String> {
    // The first frame: the picture to compare the next ones with.
    next(t, Duration::from_secs(3), |_| true).ok_or("no frames from the window")?;

    log("checking that the window is still without input");
    if let Some(r) = changes(t, QUIET) {
        return Err(format!(
            "the window changed with no input ({r:?} px): turn off cursor blinking and anything animated"
        ));
    }

    log("finding the typing row");
    front(t)?;
    t.press(keys::LETTER);
    let first = next(t, TIMEOUT, |f| f.changed.is_some())
        .ok_or("the window did not change after a key press: is a shell or cat running in it?")?;
    let mut row = first.changed.unwrap();
    if let Some(r) = changes(t, ROW) {
        row = row.union(r);
    }
    t.press(keys::BACKSPACE);
    changes(t, ROW);
    let band = band(row, t.scale());
    log(&format!("typing row: pixels {}..{}", band.0, band.1));

    let mut out = Samples::default();
    let (mut in_a_row, mut typed) = (0, 0);
    let mut random = Xorshift(t.now() | 1);
    let total = s.warmup + s.samples;
    for i in 0..total {
        if typed == s.line {
            erase(t, typed, band)?;
            typed = 0;
        }
        // Presses land at random points of the display's refresh cycle.
        t.idle(Duration::from_millis(10 + random.next() % 30));
        front(t)?;
        t.drain();
        let t0 = t.now();
        t.press(keys::LETTER);
        typed += 1;
        match next(t, TIMEOUT, |f| f.display >= t0 && on_row(f, band)) {
            Some(f) => {
                in_a_row = 0;
                if i >= s.warmup {
                    out.latency.push(t.ms(f.display as i64 - t0 as i64));
                    out.arrival.push(t.ms(f.arrived as i64 - t0 as i64));
                }
            }
            None => {
                out.lost += 1;
                in_a_row += 1;
                if in_a_row == 3 {
                    erase(t, typed, band)?;
                    return Err("three presses in a row changed nothing on the typing row".into());
                }
            }
        }
        changes(t, SETTLE);
        if (i + 1) % 50 == 0 {
            log(&format!("{} of {total}", i + 1));
        }
    }
    erase(t, typed, band)?;
    Ok(out)
}

/// The rows of the frame that count as the typing row: the rows the first letter changed,
/// with 4 points to spare.
pub fn band(row: Rect, scale: f64) -> (usize, usize) {
    let pad = (4.0 * scale) as usize;
    (row.y0.saturating_sub(pad), row.y1 + pad)
}

/// Whether the frame changed something on the typing row.
pub fn on_row(f: &Frame, band: (usize, usize)) -> bool {
    f.changed.is_some_and(|r| r.y0 < band.1 && r.y1 > band.0)
}

/// The next frame that passes the test, within the time.
fn next(t: &mut impl Target, within: Duration, test: impl Fn(&Frame) -> bool) -> Option<Frame> {
    let deadline = t.now() + t.ticks(within);
    while let Some(f) = t.frame(deadline) {
        if test(&f) {
            return Some(f);
        }
    }
    None
}

/// Everything that changed in the window during the time.
fn changes(t: &mut impl Target, time: Duration) -> Option<Rect> {
    let deadline = t.now() + t.ticks(time);
    let mut out: Option<Rect> = None;
    while let Some(f) = t.frame(deadline) {
        if let Some(r) = f.changed {
            out = Some(out.map_or(r, |o| o.union(r)));
        }
    }
    out
}

/// Stops the run when another app came to the front. The keys go to the measured app's
/// pid only, but a person at the Mac means the run is no longer undisturbed.
fn front(t: &mut impl Target) -> Result<(), String> {
    if t.in_front() {
        Ok(())
    } else {
        Err("another app came to the front: the run stopped".into())
    }
}

fn erase(t: &mut impl Target, typed: usize, band: (usize, usize)) -> Result<(), String> {
    for _ in 0..typed {
        front(t)?;
        t.press(keys::BACKSPACE);
        next(t, TIMEOUT, |f| on_row(f, band));
        changes(t, Duration::from_millis(5));
    }
    changes(t, SETTLE);
    Ok(())
}

struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// The live window of a running app.
struct Live {
    pid: i32,
    capture: Capture,
}

impl Target for Live {
    fn now(&mut self) -> u64 {
        clock::now()
    }
    fn ticks(&self, d: Duration) -> u64 {
        clock::ticks(d)
    }
    fn ms(&self, ticks: i64) -> f64 {
        clock::ms(ticks)
    }
    fn scale(&self) -> f64 {
        self.capture.scale
    }
    fn press(&mut self, code: u16) {
        keys::press(self.pid, code);
    }
    fn in_front(&mut self) -> bool {
        keys::frontmost() == Some(self.pid)
    }
    fn frame(&mut self, deadline: u64) -> Option<Frame> {
        loop {
            if let Ok(f) = self.capture.frames.try_recv() {
                return Some(f);
            }
            if clock::now() >= deadline {
                return None;
            }
            pump(Duration::from_millis(1));
        }
    }
    fn drain(&mut self) {
        while self.capture.frames.try_recv().is_ok() {}
    }
    fn idle(&mut self, d: Duration) {
        pump(d);
    }
}

/// Measures the app's largest window.
pub fn run(pid: i32, settings: &Settings, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    let (window, app) = find_window(pid)?;
    keys::bring_front(pid)?;
    let capture = Capture::start(&window)?;
    // SAFETY: a plain getter on a valid object.
    let frame = unsafe { window.frame() };
    let scale = capture.scale;
    let mut live = Live { pid, capture };
    let samples = time_presses(&mut live, settings, log)?;
    Ok(Report {
        app,
        pid,
        window: (frame.size.width, frame.size.height),
        scale,
        samples,
    })
}

/// The app's largest on-screen window at the normal level.
pub fn find_window(pid: i32) -> Result<(Retained<SCWindow>, String), String> {
    for attempt in 0.. {
        let mut best: Option<(f64, Retained<SCWindow>, String)> = None;
        for w in windows()? {
            // SAFETY: plain getters on valid ScreenCaptureKit objects.
            let (owner, layer, frame) =
                unsafe { (w.owningApplication(), w.windowLayer(), w.frame()) };
            let Some(owner) = owner else { continue };
            // SAFETY: as above.
            if unsafe { owner.processID() } != pid || layer != 0 {
                continue;
            }
            let area = frame.size.width * frame.size.height;
            if best.as_ref().is_none_or(|b| area > b.0) {
                // SAFETY: as above.
                let name = unsafe { owner.applicationName() }.to_string();
                best = Some((area, w, name));
            }
        }
        if let Some((_, w, name)) = best {
            return Ok((w, name));
        }
        if attempt == 25 {
            break;
        }
        pump(Duration::from_millis(200));
    }
    Err(format!("pid {pid} has no window on screen"))
}

/// The pid of the app with this name or bundle identifier that has a window on screen.
pub fn find_app(name: &str) -> Result<i32, String> {
    let mut pids: Vec<i32> = Vec::new();
    for w in windows()? {
        // SAFETY: plain getters on valid ScreenCaptureKit objects.
        let Some(owner) = (unsafe { w.owningApplication() }) else {
            continue;
        };
        // SAFETY: as above.
        let (app, id, pid) = unsafe {
            (
                owner.applicationName(),
                owner.bundleIdentifier(),
                owner.processID(),
            )
        };
        if (app.to_string().eq_ignore_ascii_case(name) || id.to_string().eq_ignore_ascii_case(name))
            && !pids.contains(&pid)
        {
            pids.push(pid);
        }
    }
    match pids[..] {
        [pid] => Ok(pid),
        [] => Err(format!("no app named {name} with a window on screen")),
        _ => Err(format!(
            "several apps named {name}: pids {pids:?}; pass --pid"
        )),
    }
}

#[cfg(test)]
mod tests;
