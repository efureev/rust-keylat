# keylat

**English** · [Русский](README.ru.md)

![keylat: a key press goes to the measured window, ScreenCaptureKit returns its frames, and the latency is the time from the press to the first changed frame on screen](docs/img/hero.png)

keylat measures input latency on macOS: the time from a key press to the frame on screen that shows the letter.
It works with any app that has a window, so terminals, editors and other programs can be compared the same way.
It needs nothing in the measured app, and no Java or special hardware.

**Status:** early. The self-test passed on one Mac (Apple M5 Pro, macOS 27.2): a 50 ms bait delay measured
as 48.6 ms. Run `keylat selftest` on your Mac before you trust the numbers.

## How it works

keylat posts a key press to the app and records the time. It then reads the window's frames through
ScreenCaptureKit and finds the first frame on screen that changed on the typing row. The latency is the time
from the press to that frame. After a line of letters, keylat erases them with Backspace and starts the line again.
It runs hundreds of presses and prints the distribution.

The details, including what the number includes and how precise it is, are in [docs/method.md](docs/method.md).

## Requirements

- macOS 14.2 or newer. Tested on Apple Silicon.
- Rust 1.100 or newer, to build.
- Two permissions for the terminal app that runs keylat (see below).

## Install

```sh
cargo install --git https://github.com/efureev/rust-keylat
```

Or build from a clone: `cargo build --release`. The binary is `target/release/keylat`.

Or take the binary for Apple Silicon from [Releases](https://github.com/efureev/rust-keylat/releases): unpack it
and put `keylat` on your PATH. It is signed ad hoc, not notarized, so if you downloaded it with a browser,
remove the quarantine first: `xattr -d com.apple.quarantine keylat`. Check it with the `.sha256` file next to it.

## Permissions

macOS allows two things only with your consent. It grants them to the app the command runs in (Terminal,
iTerm2, Warp and so on), not to keylat itself:

| Permission | System Settings → Privacy & Security | Why |
|---|---|---|
| Screen Recording | Screen & System Audio Recording | to read the measured window's frames |
| Accessibility | Accessibility | to post key presses to another app |

```sh
keylat check             # what is granted
keylat check --request   # ask macOS for what is missing
```

After you grant a permission, quit and reopen the terminal app: macOS applies the grant to new processes.
While these permissions are on, any program run in that terminal can read the screen and press keys in other
apps. If you only need them for a measurement, turn them off afterwards.

## Usage

1. Open the window to measure. In a terminal, run `cat`: the kernel echoes the letters, so the shell's own
   latency stays out of the result. Turn off cursor blinking (see [docs/terminals.md](docs/terminals.md)).
2. From another terminal app, run keylat and leave the Mac alone until it finishes. 200 presses take about
   a minute. keylat refuses to measure the app it runs in: the letters would land in its own input.

```sh
keylat measure --app Ghostty                    # by app name or bundle identifier
keylat measure --pid 4242 --samples 500 --json  # by process id; samples as JSON
keylat selftest                                 # checks keylat on its own bait window
```

keylat brings the app to the front and measures its front window: the one the app's key presses go to. Key
presses go to the measured app's process only, never to the app in front. If another app comes to the front,
or you press Ctrl-C (or keylat gets SIGTERM, or its terminal closes), keylat stops typing and erases the
letters it typed; a second Ctrl-C quits at once. If another window of the measured app comes to its front,
keylat stops typing and erasing at once, since the keys would go to that window, and says how many of its
letters are left in the measured one. A measured window that only left the screen (another desktop, the app
hidden) is erased as when another app is in front; a closed one is not, as its letters went with it. With
several instances of one app, bring the one to measure to the front yourself and pass its `--pid`: macOS may
refuse to bring a particular instance forward.

### Options

| Option | Default | Meaning |
|---|---|---|
| `--app NAME` | — | the app by name (`Ghostty`) or bundle identifier (`com.mitchellh.ghostty`) |
| `--pid PID` | — | the app by process id |
| `--samples N` | 200 (100 for `selftest`) | presses that are timed, at most 100 000 |
| `--warmup N` | 10 | presses before timing starts, at most 10 000 |
| `--line N` | 40 | letters on the line before keylat erases them; at most 200, and 50 for `selftest` |
| `--json` | off | print the samples as JSON instead of the summary |
| `--delay MS` | 50 | `selftest`: the bait's delay, more than 0 and less than 500 |

### Output

```
<app> (pid <pid>), window <w>x<h> pt at <scale>x, <n> samples, <k> lost
screen   min …  p50 …  mean …  p90 …  p99 …  max …  sd …
arrival  min …  p50 …  mean …  p90 …  p99 …  max …  sd …
```

- **screen** is the latency: from the key press to the moment the changed frame reached the screen, in
  milliseconds.
- **arrival** is the time until the frame reached keylat. It is screen latency plus the capture's own delay,
  shown so you can see that delay. It is not part of the result.
- **lost** counts timed presses (not warm-up ones) that changed nothing on the typing row within a second.
  keylat does not erase such letters: if one shows later, it stays. Three lost presses in a row stop the run.
- **note: … may be left** appears when a letter was drawn in the same frame as something else, such as the
  app going inactive: it may have shown, and keylat does not erase it, so as not to take a character of yours.

With `--json`, keylat prints one object: `app`, `pid`, `window` (width and height in points), `scale`,
`lost`, `maybe_left` (letters that may be left, as in the note above), `latency_ms` and `arrival_ms` (every
sample, in press order).

Exit codes: 0 on success, 1 when the run fails (the reason is printed), 2 for wrong usage, 130 after Ctrl-C.

## Self-test

`keylat selftest` checks keylat against a known answer. It starts its own bait window twice: once showing each
press at once, and once 50 ms later. The difference between the two mean latencies must be 50 ms, within 3 ms.
If it is not, keylat's timing is wrong and its numbers should not be used. Run the self-test after every change
to keylat and on every new Mac. What it does not catch is listed in [docs/method.md](docs/method.md#the-self-test).

## Limits

- The window must be visible, with nothing covering the typing row.
- Nothing else in the window may change while keylat runs: a blinking cursor, a clock or an animation stops
  the run at the start. Later, while the measured app is in front, any change outside the typing row stops typing
  and erasing at once, and keylat's letters stay: it may mean another tab or pane of the window is in front, and
  the keys would go there. Once another app is in front, only a change that touches the typing row stops the
  erasing: an app redraws its title bar as it goes inactive, and a tab cannot change without bringing it back.
  keylat cannot see a switch to a pane beside the measured one when only that row changes (for example,
  panes side by side with dimming of inactive panes turned off): leave the panes alone while it runs.
- The first letter, which keylat uses to find the typing row, must change only that row.
- A line of `--line` letters must fit in one row of the window. A letter that wraps to the next row changes
  the window outside the typing row and stops the run; the letters stay.
- After each letter and each Backspace keylat waits until the typing row has been still for 100 ms. A program
  that redraws the row later than that can pass its redraw off as the answer to the next letter; one that keeps
  changing the row for more than a second stops the run.
- Inside tmux or screen keylat cannot tell which terminal it runs in, so it cannot refuse to measure it: there,
  make sure the measured app is another one.
- keylat presses the key at the A position. It types whatever letter the current keyboard layout puts there.
- The result does not include the keyboard itself or the pixels of the panel switching (see
  [docs/method.md](docs/method.md)).

## Documents

| Document | What is in it |
|---|---|
| [docs/method.md](docs/method.md) | What keylat times, step by step; what the number includes; precision |
| [docs/terminals.md](docs/terminals.md) | Comparing terminals: conditions, settings per terminal, reporting |
| [docs/architecture.md](docs/architecture.md) | The code: modules, threads, the bait, tests, conventions |

## License

MIT or Apache-2.0, at your option.
