//! The bait window's view, on the main thread and off screen: each key press shows a block,
//! after the delay and not before, and Backspace takes one away. The self-test is only as
//! good as this.

use std::time::{Duration, Instant};

use keylat::bait::{BaitView, make_bundle};
use keylat::pump;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSApplication, NSColorSpace, NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// A test: its name and its body, run on the main thread.
type Test = (&'static str, fn(MainThreadMarker));

fn main() {
    let mtm = MainThreadMarker::new().expect("harness = false runs tests on the main thread");
    let _ = NSApplication::sharedApplication(mtm);
    let tests: [Test; 4] = [
        (
            "a_press_shows_a_block_at_once_without_a_delay",
            a_press_shows_a_block_at_once_without_a_delay,
        ),
        (
            "backspace_takes_a_block_away_and_stops_at_none",
            backspace_takes_a_block_away_and_stops_at_none,
        ),
        (
            "with_a_delay_the_block_shows_after_it_and_not_before",
            with_a_delay_the_block_shows_after_it_and_not_before,
        ),
        ("the_bundle_holds_the_executable_and_names_it", |_| {
            the_bundle_holds_the_executable_and_names_it()
        }),
    ];
    let filter = std::env::args().nth(1).filter(|a| !a.starts_with('-'));
    for (name, test) in tests {
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            continue;
        }
        test(mtm);
        println!("test {name} ... ok");
    }
}

fn view(mtm: MainThreadMarker, delay: f64) -> Retained<BaitView> {
    let view = BaitView::new(mtm, delay);
    view.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(640.0, 120.0),
    ));
    view
}

fn press(view: &BaitView, code: u16) {
    let chars = NSString::from_str(if code == 51 { "\u{7f}" } else { "a" });
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        &chars,
        &chars,
        false,
        code,
    )
    .expect("a key event");
    // SAFETY: keyDown: takes an NSEvent; the view is alive.
    let _: () = unsafe { msg_send![view, keyDown: &*event] };
}

/// Brightness (0 black, 1 white) of the view's pixel at a point, drawn off screen.
fn brightness(view: &BaitView, x: f64, y: f64) -> f64 {
    let bounds = view.bounds();
    let rep = view
        .bitmapImageRepForCachingDisplayInRect(bounds)
        .expect("a bitmap");
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
    let scale = rep.pixelsWide() as f64 / bounds.size.width;
    let color = rep
        .colorAtX_y((x * scale) as isize, (y * scale) as isize)
        .and_then(|c| c.colorUsingColorSpace(&NSColorSpace::genericRGBColorSpace()))
        .expect("an RGB pixel");
    (color.redComponent() + color.greenComponent() + color.blueComponent()) / 3.0
}

/// The middle of the n-th block (the bait draws 10×20 pt blocks from x 20, y 30, 12 pt apart).
fn block(n: usize) -> (f64, f64) {
    (25.0 + n as f64 * 12.0, 40.0)
}

fn a_press_shows_a_block_at_once_without_a_delay(mtm: MainThreadMarker) {
    let v = view(mtm, 0.0);
    assert_eq!(v.blocks(), 0);
    assert!(
        brightness(&v, block(0).0, block(0).1) > 0.9,
        "white before any press"
    );
    press(&v, 0);
    assert_eq!(v.blocks(), 1);
    assert!(
        brightness(&v, block(0).0, block(0).1) < 0.1,
        "the first block is black"
    );
    assert!(
        brightness(&v, block(1).0, block(1).1) > 0.9,
        "the second is not drawn yet"
    );
    assert!(
        brightness(&v, block(0).0, 10.0) > 0.9,
        "the row above stays white"
    );
    press(&v, 0);
    assert_eq!(v.blocks(), 2);
    assert!(
        brightness(&v, block(1).0, block(1).1) < 0.1,
        "the second block is black"
    );
}

fn backspace_takes_a_block_away_and_stops_at_none(mtm: MainThreadMarker) {
    let v = view(mtm, 0.0);
    press(&v, 0);
    press(&v, 0);
    press(&v, 51);
    assert_eq!(v.blocks(), 1);
    assert!(
        brightness(&v, block(1).0, block(1).1) > 0.9,
        "the erased block is white again"
    );
    press(&v, 51);
    press(&v, 51);
    assert_eq!(v.blocks(), 0);
}

fn with_a_delay_the_block_shows_after_it_and_not_before(mtm: MainThreadMarker) {
    let v = view(mtm, 0.05);
    let start = Instant::now();
    press(&v, 0);
    assert_eq!(v.blocks(), 0, "nothing at the press");
    pump(Duration::from_millis(40));
    assert_eq!(
        v.blocks(),
        0,
        "nothing 40 ms later: timers never fire early"
    );
    while v.blocks() == 0 && start.elapsed() < Duration::from_secs(2) {
        pump(Duration::from_millis(1));
    }
    assert_eq!(v.blocks(), 1, "the block after the delay");
    assert!(
        start.elapsed() >= Duration::from_millis(50),
        "{:?}",
        start.elapsed()
    );
    press(&v, 51);
    assert_eq!(v.blocks(), 1, "the erase waits for the delay too");
    pump(Duration::from_millis(100));
    assert_eq!(v.blocks(), 0);
}

fn the_bundle_holds_the_executable_and_names_it() {
    let dir = std::env::temp_dir().join(format!("keylat-test-bundle-{}", std::process::id()));
    let bundle = make_bundle(&dir).expect("the bundle");
    let plist = std::fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap();
    assert!(
        plist.contains("<key>CFBundleExecutable</key><string>keylat</string>"),
        "{plist}"
    );
    assert!(
        plist.contains("<key>CFBundlePackageType</key><string>APPL</string>"),
        "{plist}"
    );
    let copy = std::fs::metadata(bundle.join("Contents/MacOS/keylat")).unwrap();
    let exe = std::fs::metadata(std::env::current_exe().unwrap()).unwrap();
    assert_eq!(copy.len(), exe.len());
    std::fs::remove_dir_all(&dir).unwrap();
}
