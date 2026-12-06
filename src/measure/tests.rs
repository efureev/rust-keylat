//! The run against a scripted window: virtual time in nanoseconds, a letter shows after a
//! set delay, and the window can blink, lose presses, send stray frames or lose focus.

use std::collections::VecDeque;
use std::time::Duration;

use super::*;

const MS: u64 = 1_000_000;
/// The typing row of the scripted window, in pixels.
const ROW: Rect = Rect {
    x0: 10,
    y0: 100,
    x1: 30,
    y1: 140,
};

struct Fake {
    now: u64,
    frames: VecDeque<Frame>,
    /// Delay from a letter press to its frame on screen.
    latency: u64,
    /// The capture's delay after the frame is on screen.
    capture: u64,
    /// Every n-th letter press shows nothing.
    lose_every: Option<usize>,
    /// The window changes every 500 ms on its own.
    blink: bool,
    next_blink: u64,
    /// Every letter press after the first also brings a late frame from before the press.
    stale: bool,
    /// With this letter another tab comes to the front: the whole window is redrawn.
    stray_at: Option<usize>,
    /// When the change off the row showed, and the keys sent after it.
    strayed_since: Option<u64>,
    presses_after_stray: usize,
    /// The app leaves the front after this many presses, and redraws its title bar.
    front_for: Option<usize>,
    /// The first key press also redraws the title bar: the window becomes active for real.
    title_on_first_key: bool,
    /// Going inactive, the app dims the whole window, as iTerm2 can.
    dim_inactive: bool,
    /// The letter typed as the app goes inactive is drawn in the same frame as the title bar.
    letter_with_deactivation: bool,
    /// Another window of the app becomes its front window after this many presses.
    window_for: Option<usize>,
    /// Presses that went to another window of the app.
    presses_in_other_window: usize,
    /// The measured window leaves the screen (another desktop) after this many presses: then
    /// it sends no frames, though its app still gets the keys.
    gone_for: Option<usize>,
    /// When the first key reached the window while it was off screen.
    gone_since: Option<u64>,
    /// The measured window closes after this many presses.
    closed_for: Option<usize>,
    /// Keys sent after the window closed: they reach whatever window the app shows next.
    presses_after_close: usize,
    /// Each key redraws the row once more, this long after it showed.
    echo: Option<u64>,
    /// Each letter keeps changing the row every 50 ms for 2 s.
    flicker: bool,
    /// Ctrl-C after this many letters.
    interrupt_after: Option<usize>,
    /// Something panics after this many letters.
    panic_after: Option<usize>,
    letters_after_focus_lost: usize,
    /// Backspaces with no letter of keylat's left to erase: they would erase the person's text.
    over_erased: usize,
    presses: usize,
    letters: usize,
    /// Letters on the row now, and the most there ever were.
    typed: i64,
    most_typed: i64,
}

impl Fake {
    fn new(latency_ms: u64) -> Fake {
        Fake {
            now: 0,
            frames: VecDeque::from([Frame::new(0, MS, Vec::new())]),
            latency: latency_ms * MS,
            capture: 2 * MS,
            lose_every: None,
            blink: false,
            next_blink: 500 * MS,
            stale: false,
            stray_at: None,
            strayed_since: None,
            presses_after_stray: 0,
            front_for: None,
            dim_inactive: false,
            title_on_first_key: false,
            letter_with_deactivation: false,
            window_for: None,
            presses_in_other_window: 0,
            gone_for: None,
            gone_since: None,
            closed_for: None,
            presses_after_close: 0,
            echo: None,
            flicker: false,
            interrupt_after: None,
            panic_after: None,
            letters_after_focus_lost: 0,
            over_erased: 0,
            presses: 0,
            letters: 0,
            typed: 0,
            most_typed: 0,
        }
    }

    fn show(&mut self, display: u64, changed: Rect) {
        self.show_runs(display, vec![changed]);
    }

    /// A frame that changes several runs of rows at once.
    fn show_runs(&mut self, display: u64, runs: Vec<Rect>) {
        let f = Frame::new(display, display + self.capture, runs);
        let at = self
            .frames
            .iter()
            .position(|g| g.arrived > f.arrived)
            .unwrap_or(self.frames.len());
        self.frames.insert(at, f);
    }
}

impl Fake {
    /// A key reaching the app.
    fn key(&mut self, code: u16) {
        if self.strayed_since.is_some_and(|at| self.now > at) {
            self.presses_after_stray += 1;
        }
        let in_front = self.in_front();
        if !self.exists() {
            self.presses_after_close += 1;
            self.presses += 1;
            return;
        }
        if !self.ours() {
            self.presses_in_other_window += 1;
            self.presses += 1;
            return;
        }
        if !self.visible() {
            self.gone_since.get_or_insert(self.now);
            self.presses += 1;
            if code == keys::BACKSPACE {
                if self.typed == 0 {
                    self.over_erased += 1;
                }
                self.typed = (self.typed - 1).max(0);
            }
            return;
        }
        self.presses += 1;
        if code == keys::BACKSPACE {
            if self.typed == 0 {
                self.over_erased += 1;
            }
            self.typed = (self.typed - 1).max(0);
            let shown = self.now + 5 * MS;
            self.show(shown, ROW);
            if let Some(echo) = self.echo {
                self.show(shown + echo * MS, ROW);
            }
            return;
        }
        if !in_front {
            self.letters_after_focus_lost += 1;
        }
        self.letters += 1;
        if self
            .lose_every
            .is_some_and(|n| self.letters.is_multiple_of(n))
        {
            return;
        }
        self.typed += 1;
        self.most_typed = self.most_typed.max(self.typed);
        // The first letter finds the typing row and must change only that row.
        if self.stale && self.letters > 1 {
            // A frame shown before the press that arrives after it.
            self.show(self.now - MS / 2, ROW);
        }
        if self.stray_at == Some(self.letters) {
            let at = self.now + MS;
            self.strayed_since = Some(at);
            // Another tab in front: the whole window is redrawn, the typing row included.
            self.show(
                at,
                Rect {
                    x0: 0,
                    y0: 0,
                    x1: 400,
                    y1: 300,
                },
            );
        }
        let shown = self.now + self.latency;
        // The window's first key press, or the one as the app goes inactive, also redraws the
        // title bar in the same frame.
        let with_title = (self.title_on_first_key && self.letters == 1)
            || (self.letter_with_deactivation && self.front_for == Some(self.presses));
        if with_title {
            let title = Rect {
                x0: 0,
                y0: 0,
                x1: 400,
                y1: 20,
            };
            self.show_runs(shown, vec![title, ROW]);
        } else {
            self.show(shown, ROW);
        }
        if let Some(echo) = self.echo {
            self.show(shown + echo * MS, ROW);
        }
        if self.flicker {
            for i in 1..=40 {
                self.show(shown + i * 50 * MS, ROW);
            }
        }
    }

    /// As the app goes inactive, it redraws its title bar and, in the same frame, its cursor
    /// on the typing row (hollow, as terminals draw it unfocused); with dimming, the whole
    /// window.
    fn deactivate_when_due(&mut self) {
        if self.front_for == Some(self.presses) && !self.letter_with_deactivation {
            let at = self.now + 3 * MS;
            if self.dim_inactive {
                self.show(
                    at,
                    Rect {
                        x0: 0,
                        y0: 0,
                        x1: 400,
                        y1: 300,
                    },
                );
            } else {
                let title = Rect {
                    x0: 0,
                    y0: 0,
                    x1: 400,
                    y1: 20,
                };
                let cursor = Rect {
                    x0: 30,
                    y0: ROW.y0,
                    x1: 40,
                    y1: ROW.y1,
                };
                self.show_runs(at, vec![title, cursor]);
            }
        }
    }
}

impl Target for Fake {
    fn now(&mut self) -> u64 {
        self.now
    }
    fn ticks(&self, d: Duration) -> u64 {
        d.as_nanos() as u64
    }
    fn ms(&self, ticks: i64) -> f64 {
        ticks as f64 / MS as f64
    }
    fn scale(&self) -> f64 {
        2.0
    }
    fn press(&mut self, code: u16) {
        self.key(code);
        self.deactivate_when_due();
    }
    fn in_front(&mut self) -> bool {
        self.front_for.is_none_or(|n| self.presses < n) && self.ours() && self.visible()
    }
    fn visible(&mut self) -> bool {
        self.gone_for.is_none_or(|n| self.presses < n) && self.exists()
    }
    fn exists(&mut self) -> bool {
        self.closed_for.is_none_or(|n| self.presses < n)
    }
    fn ours(&mut self) -> bool {
        self.window_for.is_none_or(|n| self.presses < n)
    }
    fn interrupted(&mut self) -> bool {
        self.interrupt_after.is_some_and(|n| self.letters >= n)
    }
    fn frame(&mut self, deadline: u64) -> Option<Frame> {
        if self.blink
            && self.next_blink <= deadline
            && self
                .frames
                .front()
                .is_none_or(|f| f.arrived > self.next_blink)
        {
            self.now = self.now.max(self.next_blink);
            self.next_blink += 500 * MS;
            return Some(Frame::new(self.now, self.now, vec![ROW]));
        }
        match self.frames.front() {
            Some(f) if f.arrived <= deadline => {
                self.now = self.now.max(f.arrived);
                self.frames.pop_front()
            }
            _ => {
                self.now = self.now.max(deadline);
                None
            }
        }
    }
    fn idle(&mut self, d: Duration) {
        if self.panic_after.take_if(|n| self.letters >= *n).is_some() {
            panic!("a write to a closed terminal");
        }
        self.now += d.as_nanos() as u64;
    }
}

fn settings(samples: usize) -> Settings {
    Settings {
        samples,
        warmup: 10,
        line: 40,
    }
}

fn run(fake: &mut Fake, s: &Settings) -> Result<Samples, String> {
    time_presses(fake, s, &mut |_| {})
}

#[test]
fn each_letter_is_timed_from_the_press_to_its_frame_on_screen() {
    let mut fake = Fake::new(23);
    let out = run(&mut fake, &settings(100)).unwrap();
    assert_eq!(out.latency.len(), 100);
    assert!(out.latency.iter().all(|&x| x == 23.0), "{:?}", out.latency);
    assert!(out.arrival.iter().all(|&x| x == 25.0), "{:?}", out.arrival);
    assert_eq!(out.lost, 0);
}

#[test]
fn warmup_letters_are_typed_but_not_counted() {
    let mut fake = Fake::new(10);
    let out = run(
        &mut fake,
        &Settings {
            samples: 30,
            warmup: 7,
            line: 40,
        },
    )
    .unwrap();
    assert_eq!(out.latency.len(), 30);
    // One letter wakes the window, one finds the typing row, then the warmup and the timed
    // letters.
    assert_eq!(fake.letters, 2 + 7 + 30);
}

#[test]
fn every_letter_is_erased_and_a_line_never_grows_past_its_length() {
    let mut fake = Fake::new(10);
    run(
        &mut fake,
        &Settings {
            samples: 100,
            warmup: 10,
            line: 25,
        },
    )
    .unwrap();
    assert_eq!(fake.typed, 0);
    assert_eq!(fake.most_typed, 25);
}

#[test]
fn frames_from_before_the_press_are_not_the_answer() {
    let mut fake = Fake::new(17);
    fake.stale = true;
    let out = run(&mut fake, &settings(50)).unwrap();
    assert!(out.latency.iter().all(|&x| x == 17.0), "{:?}", out.latency);
}

#[test]
fn a_change_off_the_typing_row_stops_typing_and_erasing() {
    // Another tab or pane of the same window in front: the window id stays, the picture
    // changes elsewhere, and the keys would go to that tab.
    let mut fake = Fake::new(10);
    fake.stray_at = Some(20);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(err.contains("changed outside the typing row"), "{err}");
    assert_eq!(fake.presses_after_stray, 0, "a key went to the other tab");
    assert!(
        err.contains(&format!("{} are left", letters(fake.typed as usize))),
        "{err}"
    );
}

#[test]
fn a_window_still_coming_to_the_front_is_waited_for() {
    // Just brought to the front, the window animates in for 300 ms.
    let mut fake = Fake::new(10);
    for i in 1..=10 {
        fake.show(
            i * 30 * MS,
            Rect {
                x0: 0,
                y0: 0,
                x1: 400,
                y1: 300,
            },
        );
    }
    let out = run(&mut fake, &settings(20)).unwrap();
    assert_eq!(out.latency.len(), 20);
}

#[test]
fn a_window_that_changes_by_itself_is_refused_before_any_letter() {
    let mut fake = Fake::new(10);
    fake.blink = true;
    let err = run(&mut fake, &settings(10)).unwrap_err();
    assert!(err.contains("kept changing with no input"), "{err}");
    assert_eq!(fake.presses, 0);
}

#[test]
fn a_window_that_shows_nothing_is_refused() {
    let mut fake = Fake::new(10);
    fake.lose_every = Some(1);
    let err = run(&mut fake, &settings(10)).unwrap_err();
    assert!(err.contains("did not change after a key press"), "{err}");
}

#[test]
fn a_lost_press_is_counted_and_never_erased() {
    let mut fake = Fake::new(10);
    fake.lose_every = Some(5);
    let out = run(&mut fake, &settings(100)).unwrap();
    // Letters 5, 10, … are lost. The waking letter is the 1st, the row letter the 2nd, the
    // warm-up 3..=12, and the timed letters 13..=112: only these count as lost.
    let lost = (13..=112).filter(|n| n % 5 == 0).count();
    assert_eq!(out.lost, lost);
    assert_eq!(out.latency.len(), 100 - lost);
    assert_eq!(fake.typed, 0);
    assert_eq!(
        fake.over_erased, 0,
        "a Backspace for a letter that never showed"
    );
}

#[test]
fn three_lost_presses_in_a_row_stop_the_run() {
    // The waking letter and the row letter show; every letter after them is lost.
    let mut fake = LoseAfter {
        inner: Fake::new(10),
        after: 2,
    };
    let err = time_presses(&mut fake, &settings(10), &mut |_| {}).unwrap_err();
    assert!(err.contains("three presses in a row"), "{err}");
    assert_eq!(fake.inner.letters, 2 + 3);
    assert_eq!((fake.inner.typed, fake.inner.over_erased), (0, 0));
}

/// Shows the first `after` letters, then none.
struct LoseAfter {
    inner: Fake,
    after: usize,
}

impl Target for LoseAfter {
    fn now(&mut self) -> u64 {
        self.inner.now()
    }
    fn ticks(&self, d: Duration) -> u64 {
        self.inner.ticks(d)
    }
    fn ms(&self, t: i64) -> f64 {
        self.inner.ms(t)
    }
    fn scale(&self) -> f64 {
        self.inner.scale()
    }
    fn press(&mut self, code: u16) {
        self.inner.lose_every = (self.inner.letters >= self.after).then_some(1);
        self.inner.press(code);
    }
    fn in_front(&mut self) -> bool {
        self.inner.in_front()
    }
    fn ours(&mut self) -> bool {
        self.inner.ours()
    }
    fn visible(&mut self) -> bool {
        self.inner.visible()
    }
    fn exists(&mut self) -> bool {
        self.inner.exists()
    }
    fn interrupted(&mut self) -> bool {
        self.inner.interrupted()
    }
    fn frame(&mut self, deadline: u64) -> Option<Frame> {
        self.inner.frame(deadline)
    }
    fn idle(&mut self, d: Duration) {
        self.inner.idle(d);
    }
}

#[test]
fn another_app_in_front_stops_the_letters_and_erases_what_showed() {
    let mut fake = Fake::new(10);
    fake.front_for = Some(30);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(
        err.contains("another app or window came to the front"),
        "{err}"
    );
    assert_eq!(fake.letters_after_focus_lost, 0);
    assert_eq!((fake.typed, fake.over_erased), (0, 0));
}

#[test]
fn another_window_of_the_app_in_front_gets_no_letter_and_no_backspace() {
    let mut fake = Fake::new(10);
    fake.window_for = Some(30);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(
        err.contains("another app or window came to the front"),
        "{err}"
    );
    assert_eq!(
        fake.presses_in_other_window, 0,
        "a key went to the person's window"
    );
    // The letters stay in the measured window, and keylat says how many.
    assert!(
        err.contains(&format!("{} are left", letters(fake.typed as usize))),
        "{err}"
    );
    assert!(fake.typed > 0);
}

#[test]
fn a_window_that_left_the_screen_stops_the_letters_and_is_erased() {
    let mut fake = Fake::new(10);
    fake.gone_for = Some(30);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(
        err.contains("another app or window came to the front"),
        "{err}"
    );
    assert!(!err.contains("left in the measured window"), "{err}");
    assert_eq!((fake.typed, fake.over_erased), (0, 0));
    // No frames come from it, so the Backspaces do not wait for them: about 29 letters, 20 ms
    // each, not a second each.
    let erasing = fake.now - fake.gone_since.unwrap();
    assert!(erasing < 1_000 * MS, "erasing took {} ms", erasing / MS);
}

#[test]
fn a_closed_window_gets_no_backspace() {
    let mut fake = Fake::new(10);
    fake.closed_for = Some(30);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(err.contains("the measured window closed"), "{err}");
    assert!(
        err.contains(&format!("{} went with it", letters(fake.typed as usize))),
        "{err}"
    );
    assert_eq!(
        fake.presses_after_close, 0,
        "a key went to the app's next window"
    );
}

#[test]
fn a_window_dimmed_as_its_app_goes_inactive_is_not_erased() {
    // The whole window changes: keylat cannot tell it from another tab, so it stays safe.
    let mut fake = Fake::new(10);
    fake.front_for = Some(30);
    fake.dim_inactive = true;
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(err.contains("changed outside the typing row"), "{err}");
    assert!(fake.typed > 0);
    assert_eq!(fake.over_erased, 0);
}

#[test]
fn a_letter_drawn_with_the_app_going_inactive_is_reported_not_erased() {
    let mut fake = Fake::new(10);
    fake.front_for = Some(30);
    fake.letter_with_deactivation = true;
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert!(err.contains("1 letter of keylat's may be left"), "{err}");
    assert_eq!(fake.typed, 1, "the one letter stays");
    assert_eq!(fake.over_erased, 0);
}

#[test]
fn a_letter_that_may_be_left_on_the_last_press_is_reported() {
    // A waking letter and its Backspace, a row letter and its Backspace, 10 warm-up and 18
    // timed letters: press 32 is the last.
    let mut fake = Fake::new(10);
    fake.front_for = Some(32);
    fake.letter_with_deactivation = true;
    let out = run(
        &mut fake,
        &Settings {
            samples: 18,
            warmup: 10,
            line: 40,
        },
    )
    .unwrap();
    assert_eq!(out.maybe_left, 1);
    assert_eq!(out.lost, 0, "it changed the row, so it is not lost");
    assert_eq!(fake.typed, 1, "the one letter stays");
}

#[test]
fn ctrl_c_stops_the_letters_and_erases_what_showed() {
    let mut fake = Fake::new(10);
    fake.interrupt_after = Some(25);
    let err = run(&mut fake, &settings(100)).unwrap_err();
    assert_eq!(err, "interrupted");
    assert_eq!(fake.letters, 25);
    assert_eq!((fake.typed, fake.over_erased), (0, 0));
}

#[test]
fn a_panic_in_the_middle_still_erases_what_showed() {
    let mut fake = Fake::new(10);
    fake.panic_after = Some(25);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(&mut fake, &settings(100))
    }));
    assert!(caught.is_err(), "the panic goes on after erasing");
    assert_eq!(fake.letters, 25);
    assert_eq!((fake.typed, fake.over_erased), (0, 0));
}

#[test]
fn ctrl_c_before_the_first_letter_types_nothing() {
    let mut fake = Fake::new(10);
    fake.interrupt_after = Some(0);
    let err = run(&mut fake, &settings(10)).unwrap_err();
    assert_eq!(err, "interrupted");
    assert_eq!(fake.presses, 0);
}

#[test]
fn a_late_redraw_of_one_press_is_not_the_answer_to_the_next() {
    let mut fake = Fake::new(50);
    fake.echo = Some(80);
    // Short lines: many letters come right after a line was erased.
    let out = run(
        &mut fake,
        &Settings {
            samples: 100,
            warmup: 10,
            line: 10,
        },
    )
    .unwrap();
    assert!(out.latency.iter().all(|&x| x == 50.0), "{:?}", out.latency);
    assert_eq!(fake.typed, 0);
}

#[test]
fn a_row_that_keeps_changing_after_a_press_is_refused() {
    let mut fake = Fake::new(10);
    fake.flicker = true;
    let err = run(&mut fake, &settings(10)).unwrap_err();
    assert!(err.contains("kept changing"), "{err}");
    assert_eq!((fake.typed, fake.over_erased), (0, 0));
}

#[test]
fn the_typing_row_has_four_points_to_spare() {
    assert_eq!(band(ROW, 2.0), (92, 148));
    let low = Rect {
        x0: 0,
        y0: 3,
        x1: 1,
        y1: 5,
    };
    assert_eq!(band(low, 2.0), (0, 13));
}

#[test]
fn only_another_window_in_front_is_not_ours() {
    assert!(no_other_window(Some(7), 7));
    assert!(no_other_window(None, 7), "off screen is not replaced");
    assert!(!no_other_window(Some(8), 7));
}

#[test]
fn one_letter_is_one_letter() {
    assert_eq!(letters(1), "1 letter of keylat's");
    assert_eq!(letters(2), "2 letters of keylat's");
}

#[test]
fn the_log_says_how_many_letters_it_erases() {
    let mut fake = Fake::new(10);
    // Line 10: letter 1 wakes the window, 2 finds the row; letters 3..=12 fill the first
    // line, which is erased; letter 13 starts the next; Ctrl-C comes before letter 14.
    fake.interrupt_after = Some(13);
    let mut lines = Vec::new();
    let s = Settings {
        samples: 100,
        warmup: 10,
        line: 10,
    };
    let err = time_presses(&mut fake, &s, &mut |m| lines.push(m.to_string())).unwrap_err();
    assert_eq!(err, "interrupted");
    assert!(
        lines.iter().any(|l| l == "erasing 1 letter of keylat's"),
        "{lines:?}"
    );
    assert_eq!(fake.typed, 0);
}

#[test]
fn a_change_reaching_past_the_typing_row_is_noted_even_when_it_covers_it() {
    let at = |y0, y1| {
        Frame::new(
            0,
            0,
            vec![Rect {
                x0: 0,
                y0,
                x1: 10,
                y1,
            }],
        )
    };
    let row = Row::new((92, 148));
    assert!(row.on(&at(100, 140)), "inside the row: an answer");
    assert!(row.strayed(true).is_none());
    assert!(!row.on(&at(0, 300)), "the whole window: not an answer");
    assert!(row.strayed(true).is_some());
    assert!(
        row.strayed(false).is_some(),
        "it touches the row: counts with the app inactive too"
    );
    let row = Row::new((92, 148));
    assert!(!row.on(&at(140, 150)), "past the row's lower edge");
    assert!(row.strayed(true).is_some());
    // A title bar redrawn as the app goes inactive: counts only while the app is in front.
    let row = Row::new((92, 148));
    assert!(!row.on(&at(0, 20)), "elsewhere");
    assert!(row.strayed(true).is_some());
    assert!(row.strayed(false).is_none());
    // With the cursor on the typing row in the same frame: still not an answer, and with the
    // app inactive still harmless, since each run is judged on its own.
    let row = Row::new((92, 148));
    let title = Rect {
        x0: 0,
        y0: 0,
        x1: 400,
        y1: 20,
    };
    let cursor = Rect {
        x0: 30,
        y0: 100,
        x1: 40,
        y1: 140,
    };
    assert!(!row.on(&Frame::new(0, 0, vec![title, cursor])));
    assert!(row.strayed(true).is_some());
    assert!(row.strayed(false).is_none());
}

#[test]
fn a_first_key_press_that_redraws_the_title_does_not_widen_the_typing_row() {
    let mut fake = Fake::new(10);
    fake.title_on_first_key = true;
    let mut lines = Vec::new();
    run_logged(&mut fake, &mut lines);
    assert!(
        lines.iter().any(|l| l == "typing row: pixels 92..148"),
        "{lines:?}"
    );
}

fn run_logged(fake: &mut Fake, lines: &mut Vec<String>) {
    time_presses(fake, &settings(20), &mut |m| lines.push(m.to_string())).unwrap();
}
