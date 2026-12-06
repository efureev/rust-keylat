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
    /// Timed presses (not warm-up ones) with no change on the typing row within a second.
    pub lost: usize,
    /// Letters that may have shown together with something else and were not erased (see
    /// docs/method.md, step 7).
    pub maybe_left: usize,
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
    /// Whether the measured app is in front with the measured window as its front window.
    fn in_front(&mut self) -> bool;
    /// Whether no other window of the app has become its front window, the one the app's key
    /// presses go to. A measured window that is merely off screen (another desktop, the app
    /// hidden) still counts as ours.
    fn ours(&mut self) -> bool;
    /// Whether the measured window is on screen: off screen, it sends no frames.
    fn visible(&mut self) -> bool;
    /// Whether the measured window still exists: closed, its letters went with it, and
    /// Backspaces would go to whatever window the app shows next.
    fn exists(&mut self) -> bool;
    /// Whether the person asked keylat to stop (Ctrl-C).
    fn interrupted(&mut self) -> bool;
    /// The next frame, or None once host time reaches the deadline.
    fn frame(&mut self, deadline: u64) -> Option<Frame>;
    /// Lets time pass.
    fn idle(&mut self, d: Duration);
}

/// How long the window must stay still in a row before the first letter.
pub const QUIET: Duration = Duration::from_millis(1500);
/// How long keylat waits for that at most.
pub const QUIET_MAX: Duration = Duration::from_secs(8);
/// How long a press may take to show.
pub const TIMEOUT: Duration = Duration::from_secs(1);
/// After a press shows, the typing row must stay still this long before the next press:
/// later redraws of one press (a second frame, a suggestion, the cursor) must not pass for
/// the answer to the next.
pub const STILL: Duration = Duration::from_millis(100);
/// How long the typing row may keep changing after a press.
pub const SETTLE_MAX: Duration = Duration::from_secs(1);
/// The pause between Backspaces for a window off screen, which sends no frames to wait for.
pub const BLIND: Duration = Duration::from_millis(20);
/// The most letters on a line.
pub const MAX_LINE: usize = 200;

/// Times the presses: the quiet check, the typing row, then the timed letters. Every letter
/// that showed is erased again, also when the run stops early.
pub fn time_presses(
    t: &mut impl Target,
    s: &Settings,
    log: &mut dyn FnMut(&str),
) -> Result<Samples, String> {
    // The first frame: the picture to compare the next ones with.
    next(t, Duration::from_secs(3), |_| true).ok_or("no frames from the window")?;

    // A window just brought to the front redraws once or twice on its own: as it becomes
    // active, and as macOS marks it as being captured. Such a redraw only restarts the wait;
    // a window that keeps changing (a blinking cursor, a clock) never stays still long enough.
    log("waiting for the window to stay still");
    if let Err(r) = still(t, QUIET, QUIET_MAX) {
        return Err(format!(
            "the window kept changing with no input ({r:?} px): turn off cursor blinking and anything animated"
        ));
    }

    if t.interrupted() {
        return Err("interrupted".into());
    }
    // One letter typed and erased to wake the window: the first key press may redraw more
    // than the typing row (the window becoming active for real), and that must not widen it.
    log("waking the window");
    front(t)?;
    let t0 = t.now();
    t.press(keys::LETTER);
    if next(t, TIMEOUT, |f| f.display >= t0 && f.changed.is_some()).is_none() {
        return Err(
            "the window did not change after a key press: is a shell or cat running in it?".into(),
        );
    }
    let _ = settle(t, |f| f.changed.is_some());
    t.press(keys::BACKSPACE);
    let _ = settle(t, |f| f.changed.is_some());

    if t.interrupted() {
        return Err("interrupted".into());
    }
    log("finding the typing row");
    front(t)?;
    let t0 = t.now();
    t.press(keys::LETTER);
    let Some(first) = next(t, TIMEOUT, |f| f.display >= t0 && f.changed.is_some()) else {
        return Err(
            "the window did not change after a key press: is a shell or cat running in it?".into(),
        );
    };
    // Everything the first letter changed, until the window is still again.
    let settled = settle(t, |f| f.changed.is_some());
    let mut row = first.changed.unwrap();
    if let Some(r) = settled.as_ref().ok().copied().flatten() {
        row = row.union(r);
    }
    let band = band(row, t.scale());
    let row = Row::new(band);
    if let Some(stopped) = erase(t, 1, &row) {
        return Err(stopped);
    }
    settled?;
    log(&format!("typing row: pixels {}..{}", band.0, band.1));

    let (mut typed, mut maybe) = (0, 0);
    // Erase also when something panics in the middle (a failed write to a closed terminal,
    // say): the letters must not stay behind.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        timed(t, s, &row, &mut typed, &mut maybe, log)
    }));
    if typed > 0 && !matches!(result, Ok(Ok(_))) {
        log(&format!("erasing {}", letters(typed)));
    }
    let stopped = erase(t, typed, &row);
    let result = result.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    let result = match (result, stopped) {
        (result, None) => result,
        (Ok(_), Some(stopped)) => Err(stopped),
        (Err(e), Some(stopped)) if stopped.starts_with(&e) => Err(stopped),
        (Err(e), Some(stopped)) => Err(format!("{e}; {stopped}")),
    };
    match result {
        Err(e) if maybe > 0 => Err(format!(
            "{e}; {} may be left in the measured window too",
            letters(maybe)
        )),
        Ok(mut samples) => {
            samples.maybe_left = maybe;
            Ok(samples)
        }
        result => result,
    }
}

/// The timed letters. `typed` counts the letters on the row now: only letters that showed,
/// so that erasing never takes away more than keylat typed.
fn timed(
    t: &mut impl Target,
    s: &Settings,
    row: &Row,
    typed: &mut usize,
    maybe: &mut usize,
    log: &mut dyn FnMut(&str),
) -> Result<Samples, String> {
    let mut out = Samples::default();
    let mut in_a_row = 0;
    let mut random = Xorshift(t.now() | 1);
    let total = s.warmup + s.samples;
    for i in 0..total {
        if *typed >= s.line {
            let stopped = erase(t, *typed, row);
            *typed = 0;
            if let Some(stopped) = stopped {
                return Err(stopped);
            }
        }
        // Presses land at random points of the display's refresh cycle.
        t.idle(Duration::from_millis(10 + random.next() % 30));
        if t.interrupted() {
            return Err("interrupted".into());
        }
        front(t)?;
        row.look(t);
        if let Some(why) = row.strayed(true) {
            return Err(why);
        }
        let t0 = t.now();
        row.mixed.set(false);
        t.press(keys::LETTER);
        let answer = next(t, TIMEOUT, |f| row.on(f) && f.display >= t0);
        let mixed = answer.is_none() && row.mixed.get();
        if answer.is_some() {
            *typed += 1;
        } else if mixed {
            // Shown together with something else: maybe the letter, maybe only the cursor.
            // Erasing it could take a character of the person's; it is reported instead.
            *maybe += 1;
        }
        if let Some(why) = row.strayed(t.in_front()) {
            return Err(why);
        }
        match answer {
            Some(f) => {
                in_a_row = 0;
                if i >= s.warmup {
                    out.latency.push(t.ms(f.display as i64 - t0 as i64));
                    out.arrival.push(t.ms(f.arrived as i64 - t0 as i64));
                }
            }
            None => {
                // A press that changed the row together with something else is not lost:
                // it is counted as a letter that may be left.
                if i >= s.warmup && !mixed {
                    out.lost += 1;
                }
                in_a_row += 1;
                if in_a_row == 3 {
                    return Err("three presses in a row changed nothing on the typing row (is the line, --line letters, wider than the window?)".into());
                }
            }
        }
        settle(t, |f| row.on(f))?;
        if (i + 1) % 50 == 0 {
            log(&format!("{} of {total}", i + 1));
        }
    }
    Ok(out)
}

/// "1 letter of keylat's", "2 letters of keylat's".
pub fn letters(n: usize) -> String {
    format!("{n} letter{} of keylat's", if n == 1 { "" } else { "s" })
}

/// Whether no window other than `ours` is the app's front window. None means the app has no
/// window on screen now: ours is off screen, not replaced.
pub fn no_other_window(front: Option<u32>, ours: u32) -> bool {
    front.is_none_or(|w| w == ours)
}

/// The rows of the frame that count as the typing row: the rows the first letter changed,
/// with 4 points to spare.
pub fn band(row: Rect, scale: f64) -> (usize, usize) {
    let pad = (4.0 * scale) as usize;
    (row.y0.saturating_sub(pad), row.y1 + pad)
}

/// The typing row while the run goes on: it notes every change elsewhere in the window. Such
/// a change means the window may show something else now, such as another tab or pane in
/// front, and its key presses may go there.
struct Row {
    band: (usize, usize),
    /// All changes past the typing row.
    stray: std::cell::Cell<Option<Rect>>,
    /// Those of them that touch the typing row too, as a tab switch or dimming does.
    stray_on_row: std::cell::Cell<Option<Rect>>,
    /// A frame changed the typing row and something else at once: a letter may have shown
    /// in it, or only the cursor.
    mixed: std::cell::Cell<bool>,
}

impl Row {
    fn new(band: (usize, usize)) -> Row {
        Row {
            band,
            stray: std::cell::Cell::new(None),
            stray_on_row: std::cell::Cell::new(None),
            mixed: std::cell::Cell::new(false),
        }
    }

    /// Whether the frame changed the typing row and nothing else. Each run of changed rows
    /// is judged on its own: a run past the row is noted, even when it covers the row too
    /// (switching tabs redraws the whole window, the row included), while a title bar and a
    /// cursor redrawn in one frame are a run elsewhere and a run on the row.
    fn on(&self, f: &Frame) -> bool {
        let mut on = false;
        let mut stray = false;
        for &r in &f.spans {
            if r.y0 >= self.band.0 && r.y1 <= self.band.1 {
                on = true;
                continue;
            }
            stray = true;
            let add = |cell: &std::cell::Cell<Option<Rect>>| {
                cell.set(Some(cell.get().map_or(r, |o| o.union(r))))
            };
            add(&self.stray);
            if r.y0 < self.band.1 && r.y1 > self.band.0 {
                add(&self.stray_on_row);
            }
        }
        if on && stray {
            self.mixed.set(true);
        }
        on && !stray
    }

    /// Looks at the frames that have arrived by now.
    fn look(&self, t: &mut impl Target) {
        let now = t.now();
        while let Some(f) = t.frame(now) {
            self.on(&f);
        }
    }

    /// Why keys may no longer reach the typing row, if they may not. While the app is in
    /// front, any change past the row counts. Once it is not, a tab or pane can only change
    /// by bringing it back, and the app redraws its title bar on its own as it goes inactive:
    /// then only changes that touch the typing row count.
    fn strayed(&self, in_front: bool) -> Option<String> {
        let stray = if in_front {
            self.stray.get()
        } else {
            self.stray_on_row.get()
        };
        stray.map(|r| {
            format!("the window changed outside the typing row ({r:?} px): another tab or pane may be in front")
        })
    }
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

/// Waits until the window has not changed for `need` in a row, at most `max`; everything
/// that changed meanwhile when it never stayed still that long.
fn still(t: &mut impl Target, need: Duration, max: Duration) -> Result<(), Rect> {
    let start = t.now();
    let mut last = start;
    let mut seen: Option<Rect> = None;
    loop {
        match t.frame(last + t.ticks(need)) {
            None => return Ok(()),
            Some(f) => {
                if let Some(r) = f.changed {
                    seen = Some(seen.map_or(r, |o| o.union(r)));
                    last = t.now();
                    if last - start > t.ticks(max) {
                        return Err(seen.unwrap());
                    }
                }
            }
        }
    }
}

/// Waits until no frame passes the test for [`STILL`]; everything those frames changed.
/// Fails when they keep coming for longer than [`SETTLE_MAX`].
fn settle(t: &mut impl Target, test: impl Fn(&Frame) -> bool) -> Result<Option<Rect>, String> {
    let start = t.now();
    let mut last = start;
    let mut out: Option<Rect> = None;
    loop {
        let deadline = last + t.ticks(STILL);
        match t.frame(deadline) {
            None => return Ok(out),
            Some(f) if test(&f) => {
                if let Some(r) = f.changed {
                    out = Some(out.map_or(r, |o| o.union(r)));
                }
                last = t.now();
                if last - start > t.ticks(SETTLE_MAX) {
                    return Err(format!(
                        "the typing row kept changing for {} ms after a press: turn off anything animated",
                        SETTLE_MAX.as_millis()
                    ));
                }
            }
            Some(_) => {}
        }
    }
}

/// Stops the run when another app came to the front: a person at the Mac means the run is
/// no longer undisturbed. Erasing goes on: the keys go to the measured app's pid only.
fn front(t: &mut impl Target) -> Result<(), String> {
    if t.in_front() {
        Ok(())
    } else {
        Err("the measured window is no longer in front (another app or window came to the front, or it left the screen): the run stopped".into())
    }
}

/// Erases `typed` letters, each time waiting for the row to change and then to be still, so
/// that a late redraw after a Backspace cannot pass for the answer to the next letter. Stops
/// when a Backspace could reach another window: when another window of the app came to its
/// front, or the measured window closed. Says why when it stopped.
fn erase(t: &mut impl Target, typed: usize, row: &Row) -> Option<String> {
    for done in 0..typed {
        let left = typed - done;
        let (n, are) = (letters(left), if left == 1 { "is" } else { "are" });
        row.look(t);
        if let Some(why) = row.strayed(t.in_front()) {
            return Some(format!("{why}: {n} {are} left in the measured window"));
        }
        if !t.exists() {
            return Some(format!(
                "the measured window closed: {} went with it",
                letters(left)
            ));
        }
        if !t.ours() {
            return Some(format!(
                "another window of the app came to the front: {n} {are} left in the measured window"
            ));
        }
        if !t.visible() {
            // No frames come from a window off screen: nothing to wait for.
            t.press(keys::BACKSPACE);
            t.idle(BLIND);
            continue;
        }
        let t0 = t.now();
        t.press(keys::BACKSPACE);
        next(t, TIMEOUT, |f| row.on(f) && f.display >= t0);
        // A row that will not settle has already stopped the run or will stop it; the
        // erasing goes on regardless.
        let _ = settle(t, |f| row.on(f));
    }
    None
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
    /// The measured window.
    window: u32,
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
        keys::frontmost() == Some(self.pid) && keys::front_window(self.pid) == Some(self.window)
    }
    fn ours(&mut self) -> bool {
        no_other_window(keys::front_window(self.pid), self.window)
    }
    fn visible(&mut self) -> bool {
        keys::on_screen(self.window)
    }
    fn exists(&mut self) -> bool {
        keys::exists(self.window)
    }
    fn interrupted(&mut self) -> bool {
        keys::interrupted()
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
    fn idle(&mut self, d: Duration) {
        pump(d);
    }
}

/// Measures the app's front window: the one its key presses go to.
pub fn run(pid: i32, settings: &Settings, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    if keys::is_own(pid) {
        return Err(format!(
            "pid {pid} is the app keylat runs in: its letters would land in keylat's own input; run keylat from another app"
        ));
    }
    keys::bring_front(pid)?;
    let (window, app) = find_window(pid)?;
    // SAFETY: a plain getter on a valid object.
    let id = unsafe { window.windowID() };
    // The window draws itself anew when it becomes the key window: wait for that before the
    // capture starts, so that the redraw does not pass for a change of its own.
    for _ in 0..250 {
        if keys::front_window(pid) == Some(id) {
            break;
        }
        pump(Duration::from_millis(20));
    }
    let capture = Capture::start(&window)?;
    // SAFETY: a plain getter on a valid object.
    let frame = unsafe { window.frame() };
    let scale = capture.scale;
    let mut live = Live {
        pid,
        window: id,
        capture,
    };
    let samples = time_presses(&mut live, settings, log)?;
    Ok(Report {
        app,
        pid,
        window: (frame.size.width, frame.size.height),
        scale,
        samples,
    })
}

/// The app's front window, as ScreenCaptureKit knows it, and the app's name.
pub fn find_window(pid: i32) -> Result<(Retained<SCWindow>, String), String> {
    for attempt in 0.. {
        if let Some(id) = keys::front_window(pid) {
            for w in windows()? {
                // SAFETY: plain getters on valid ScreenCaptureKit objects.
                if unsafe { w.windowID() } != id {
                    continue;
                }
                // SAFETY: as above.
                let name = unsafe { w.owningApplication() }
                    // SAFETY: as above.
                    .map(|o| unsafe { o.applicationName() }.to_string())
                    .unwrap_or_default();
                return Ok((w, name));
            }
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
            "several apps named {name}: pids {pids:?}; bring the one to measure to the front and pass its --pid"
        )),
    }
}

#[cfg(test)]
mod tests;
