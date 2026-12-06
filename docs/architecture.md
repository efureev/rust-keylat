# keylat: the code

**English** · [Русский](architecture.ru.md)

keylat is one Rust binary, macOS only. Its modules form a library (`src/lib.rs`) so that tests can reach them, and
`src/main.rs` only runs the command. It talks to the system directly through the `objc2` bindings: AppKit,
ScreenCaptureKit, Core Graphics, Core Media and Core Video. Platform calls are `unsafe`, and every `unsafe`
block carries a `SAFETY:` comment.

## Modules

| Module | What it does |
|---|---|
| `main.rs` | Runs a command |
| `lib.rs` | The modules; `pump`, which runs the main run loop while keylat waits |
| `cli.rs` | Parses the command line into a `Command`; the usage text |
| `measure.rs` | The algorithm of a run (`time_presses`) over a `Target`; the live target; finding the app and its window |
| `capture.rs` | The ScreenCaptureKit stream of one window; the frame diff |
| `keys.rs` | Posting key presses; the app in front and its focused window (Accessibility); keylat's own processes; Ctrl-C; the two permissions |
| `bait.rs` | The bait window, its app bundle for the self-test, and cleaning up after interrupted self-tests |
| `clock.rs` | Host time in mach ticks, and conversion to milliseconds |
| `stats.rs` | The summary: percentiles, mean, standard deviation |
| `output.rs` | The printed summary and the JSON |

## Threads

- **The main thread** runs the command. While it waits for a frame, it runs the main run loop in short slices
  (`pump`), because AppKit updates its state, such as the app in front, through the run loop.
- **ScreenCaptureKit's callback** runs on a serial dispatch queue, `keylat.frames`. For every complete frame it
  locks the pixel buffer, copies the pixels, compares them with the frame before, and sends a `Frame` (display
  time, arrival time, the runs of changed rows) to the main thread over a channel. The copy is made under the lock, and
  the buffer goes back to ScreenCaptureKit at once.

## The Target seam

`time_presses` sees the window only through the `Target` trait: the clock, pressing a key, whether the app is in
front with the measured window as its front window, whether another window of the app has come to its front,
whether the measured window is on screen and whether it still exists, whether Ctrl-C was pressed, the next
frame, and waiting. The live target (`Live`) maps these to `mach_absolute_time`,
`CGEventPostToPid`, `NSWorkspace`, the window list (`CGWindowListCopyWindowInfo`) and the capture's channel. The tests use a scripted window with virtual
time. In it, a letter shows after a set delay, and the window can blink, lose presses, redraw the row late or
without end, send stray frames, lose the front to another app or to another of its windows, leave the screen
(and send no frames), close, or get Ctrl-C. It also counts Backspaces with nothing of keylat's
left to erase: each would erase the person's own text. The whole algorithm is therefore tested without a screen, permissions or waiting.

## The bait

`keylat bait` is a hidden command: the bait window of the self-test. `selftest` does not start it as a child
process. Since macOS 14, only Launch Services brings a new app to the front. So `selftest` writes a small app
bundle around a copy of the keylat binary into the temporary directory and starts it with `open -n`. The bait
writes its pid to a file named on its command line, and `selftest` ends it with SIGTERM when its run is over and
removes the bundle. Before each start, `selftest` ends bait apps left by an interrupted self-test and removes the
bundles of self-tests that are gone.

## Tests

| What | Command | Where it runs |
|---|---|---|
| Unit tests: the algorithm against the scripted window; the frame sink on synthetic Core Media buffers (row padding, frame status, size changes); the clock, statistics, the command line, the output | `cargo test` | any Mac, CI |
| The bait view, off screen on the main thread: a block per press, after the delay and not before, Backspace; the bundle | `cargo test --test bait` | any Mac, CI |
| The window checks against the window server, with a transparent window outside the screen: off screen it still exists, closed it does not | `cargo test --test windows` | any Mac, CI |
| The binary: usage, exit codes, `check`, `measure` without the permissions or the app | `cargo test --test cli` | any Mac, CI |
| Documents: both languages, links | `cargo test --test docs` | any Mac, CI |
| Every `unsafe` has a `SAFETY:` comment | `cargo test --test safety` | any Mac, CI |
| The whole chain on a real screen | `keylat selftest` | a Mac with the permissions, by hand |

CI runs formatting, clippy with warnings as errors, the tests and a release build on macOS
([.github/workflows/ci.yml](../.github/workflows/ci.yml)). It writes a line-coverage summary to the run's page.
The self-test needs a screen and the two permissions, which CI runners do not grant, so it runs by hand: after
any change to `capture.rs`, `keys.rs`, `measure.rs` or `bait.rs`, and on a new Mac. Only the self-test covers
the capture stream itself, posting keys, the app in front and finding the window; the coverage report shows
these as not run.

## The hero image

`docs/img/hero.png` is drawn by `scripts/hero.py` (Python with Pillow): `python3 scripts/hero.py`. Building
keylat does not need Python.

## Conventions

- Documents are in two languages: `X.md` in English and `X.ru.md` in Russian. A change to one changes the
  other in the same commit; `tests/docs.rs` checks that both exist.
- Identifiers and comments in the code are in English.
- A change to the algorithm comes with a test against the scripted window. A test that has never failed proves
  nothing: break the code on purpose once and see the test fail.
