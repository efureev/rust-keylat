//! The bait: a window that shows each key press after a set delay. Measuring it twice, with
//! no delay and with a known one, checks keylat itself: the two results must differ by the
//! delay.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSEvent, NSRectFill,
    NSRunningApplication, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSActivityOptions, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSTimer,
};

use crate::pump;

/// How much earlier than due the bait's timer fires: more than timers are late, so the
/// rest of the wait is on the clock.
const EARLY: Duration = Duration::from_millis(20);

/// The letters a line of the bait window holds.
pub const LINE: usize = 50;

const BLOCK: NSSize = NSSize {
    width: 10.0,
    height: 20.0,
};

/// The bait view's state.
pub struct Ivars {
    delay: f64,
    count: Cell<usize>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements; BaitView adds no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeylatBaitView"]
    #[ivars = Ivars]
    pub struct BaitView;

    impl BaitView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            NSColor::whiteColor().setFill();
            NSRectFill(self.bounds());
            NSColor::blackColor().setFill();
            for i in 0..self.ivars().count.get() {
                let origin = NSPoint::new(20.0 + i as f64 * (BLOCK.width + 2.0), 30.0);
                NSRectFill(NSRect::new(origin, BLOCK));
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let step = if event.keyCode() == 51 { -1 } else { 1 };
            let delay = self.ivars().delay;
            if delay == 0.0 {
                self.apply(step);
                return;
            }
            // Timers fire up to a few milliseconds late, and that lateness would add to the
            // delay the self-test checks. So the timer fires early, and the last stretch is
            // waited out on the clock.
            let due = Instant::now() + Duration::from_secs_f64(delay);
            let this = self.retain();
            let block = RcBlock::new(move |_| {
                while Instant::now() < due {
                    std::hint::spin_loop();
                }
                this.apply(step);
            });
            let early = (delay - EARLY.as_secs_f64()).max(0.0);
            // SAFETY: the timer runs on this (main) thread's run loop, where the view lives.
            unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(early, false, &block) };
        }
    }
);

impl BaitView {
    /// A bait view that shows each key press after `delay` seconds.
    pub fn new(mtm: MainThreadMarker, delay: f64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            delay,
            count: Cell::new(0),
        });
        // SAFETY: NSView's designated initializer, on an allocated object whose ivars are set.
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    /// The blocks shown now: one per letter typed and not erased.
    pub fn blocks(&self) -> usize {
        self.ivars().count.get()
    }

    fn apply(&self, step: isize) {
        let count = &self.ivars().count;
        count.set(count.get().saturating_add_signed(step));
        self.setNeedsDisplay(true);
    }
}

/// Keeps the process's timers on time while the returned token lives. Without it macOS may
/// coalesce or delay the timers of an app (App Nap), and the bait's delay would grow by
/// however late its timer fires: the self-test would measure that lateness.
pub fn hold_timers() -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInteractive,
        &NSString::from_str("keylat bait: key presses shown after an exact delay"),
    )
}

/// Runs the bait window until the process is killed.
pub fn run(delay_ms: f64, pid_file: Option<PathBuf>) -> ! {
    let mtm = MainThreadMarker::new().expect("the bait runs on the main thread");
    let _timers = hold_timers();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let rect = NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(40.0 + LINE as f64 * (BLOCK.width + 2.0), 120.0),
    );
    let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
    // SAFETY: a plain initializer; the window is kept until the process ends.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: the window stays alive for the whole process anyway.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(&format!("keylat bait, {delay_ms} ms")));
    let view = BaitView::new(mtm, delay_ms / 1000.0);
    window.setContentView(Some(&view));
    window.makeFirstResponder(Some(&view));
    window.center();
    window.makeKeyAndOrderFront(None);
    app.activate();
    if let Some(path) = pid_file {
        std::fs::write(path, std::process::id().to_string()).expect("the pid file");
    }
    app.run();
    std::process::exit(0)
}

/// The bait app's bundle identifier.
pub const BUNDLE_ID: &str = "dev.keylat.bait";

/// A running bait app; dropping it ends the app and removes its bundle.
pub struct Bait {
    pub pid: i32,
    dir: PathBuf,
}

impl Drop for Bait {
    fn drop(&mut self) {
        // SAFETY: kill has no memory preconditions.
        unsafe { libc::kill(self.pid, libc::SIGTERM) };
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Starts the bait as an app bundle around this executable, so that Launch Services brings
/// it to the front like any app.
pub fn launch(delay_ms: f64) -> Result<Bait, String> {
    end_leftovers();
    let dir = std::env::temp_dir().join(format!("keylat-bait-{}", std::process::id()));
    let bundle = make_bundle(&dir).map_err(|e| format!("the bait bundle: {e}"))?;
    let pid_file = dir.join("pid");
    let _ = std::fs::remove_file(&pid_file);
    let status = Command::new("/usr/bin/open")
        .arg("-n")
        .arg(&bundle)
        .args([
            "--args",
            "bait",
            "--delay",
            &delay_ms.to_string(),
            "--pid-file",
        ])
        .arg(&pid_file)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("open {} failed", bundle.display()));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            return Ok(Bait { pid, dir });
        }
        pump(Duration::from_millis(50));
    }
    // A bait that started just now: end it before its directory goes.
    end_bait(&pid_file);
    let _ = std::fs::remove_dir_all(&dir);
    Err("the bait did not start".into())
}

/// Ends the bait apps of self-tests that are gone (interrupted or killed) and removes their
/// bundles. A running self-test's bait is left alone.
pub fn end_leftovers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(owner) = name
            .to_str()
            .and_then(|n| n.strip_prefix("keylat-bait-"))
            .and_then(|p| p.parse::<i32>().ok())
        else {
            continue;
        };
        if alive(owner) {
            continue;
        }
        let bait = std::fs::read_to_string(entry.path().join("pid"))
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok());
        if let Some(app) =
            bait.and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
            && app
                .bundleIdentifier()
                .is_some_and(|id| id.to_string() == BUNDLE_ID)
        {
            app.forceTerminate();
        }
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

/// Ends the bait whose pid the file holds, if that pid is still a bait app.
fn end_bait(pid_file: &Path) {
    let bait = std::fs::read_to_string(pid_file)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok());
    if let Some(app) = bait.and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
        && app
            .bundleIdentifier()
            .is_some_and(|id| id.to_string() == BUNDLE_ID)
    {
        app.forceTerminate();
    }
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid, 0) == 0 || *libc::__error() == libc::EPERM }
}

/// Writes the bait's app bundle into `dir`: an Info.plist and a copy of this executable.
pub fn make_bundle(dir: &Path) -> std::io::Result<PathBuf> {
    let bundle = dir.join("Keylat Bait.app");
    let macos = bundle.join("Contents/MacOS");
    std::fs::create_dir_all(&macos)?;
    std::fs::copy(std::env::current_exe()?, macos.join("keylat"))?;
    std::fs::write(
        bundle.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>keylat</string>
  <key>CFBundleIdentifier</key><string>dev.keylat.bait</string>
  <key>CFBundleName</key><string>Keylat Bait</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#,
    )?;
    Ok(bundle)
}
