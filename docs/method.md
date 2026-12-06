# How keylat measures

**English** · [Русский](method.ru.md)

keylat answers one question: after a key is pressed, how long until the letter is on screen? This document
describes what it does step by step, what the number includes, and how far it can be trusted.

## One run

1. **The app.** The app is given by name, bundle identifier or process id. keylat refuses the app it runs in
   (itself or one of its parent processes, such as the terminal): the letters would land in its own input.
   Inside tmux or screen the terminal is not among keylat's parents, so this check cannot see it.
2. **The front.** keylat brings the app to the front through Launch Services (`open -a`), the way the Dock
   does. Since macOS 14, an app that is not in front can ask for activation but cannot take it.
3. **The window.** keylat takes the app's focused window as Accessibility reports it (`AXFocusedWindow`): the
   one the app's key presses go to. It finds that window among the windows on screen by its frame. The order
   of windows on screen is no guide: an app also owns small windows above its own, such as the input source
   indicator that appears as one types, and since macOS 26 its menu bar on every display. keylat waits until
   the window is the focused one before it starts the capture.
4. **The capture.** keylat starts a ScreenCaptureKit stream of that one window:
   - at its full pixel size, in BGRA;
   - with a minimum frame interval of 1 ms, so the display alone limits the rate;
   - without the mouse pointer or the window shadow.

   For every new frame, keylat copies the pixels and compares them with the frame before. It keeps two things:
   what changed, as runs of changed pixel rows with unchanged rows between them, and the frame's display time
   (`SCStreamFrameInfoDisplayTime`, in host-time ticks). A title bar and a cursor redrawn in one frame are two
   runs, judged one by one.
5. **The quiet check.** keylat types nothing and waits, up to 8 s, for the window to stay unchanged for 1.5 s
   in a row. A window just brought to the front redraws once or twice on its own: as it becomes active, and as
   macOS marks it as being captured (a badge in place of the window buttons). Such a redraw only restarts the
   wait. A window that keeps changing (a blinking cursor, a clock, an animation) never stays still that long,
   and the run stops: such changes could not be told apart from the letters.
6. **The typing row.** First keylat types one letter and erases it, to wake the window: its first key press
   may redraw more than the typing row, as the window becomes active for real. (The Backspace is pressed only
   if the letter changed the window.) Then keylat types one letter and waits up to 1 s for the first frame shown after the press
   that changed anything. Then it collects the changes until the window has been still for 100 ms. The rows
   that changed, with 4 points to spare above and below, become the typing row, and keylat erases the letter.
   This first letter must change only the typing row: anything else it changes widens the row.
7. **The timed letters.** For each letter, keylat:
   1. waits a random 10–39 ms, so presses land at random points of the display's refresh cycle;
   2. stops the run if you pressed Ctrl-C (or keylat got SIGTERM or SIGHUP), if another app is in front, or if
      the measured window is no longer the app's front window;
   3. looks at the frames that have already arrived and drops them; if any changed the window beyond the
      typing row (a change that covers the row and more counts too: switching tabs redraws everything), the
      run stops without erasing: another tab or pane of the window may be in front, and the keys would go
      there. Such a frame is never taken as an answer either. Once the app is no longer in front, only such
      changes that touch the typing row count: the app redraws its title bar as it goes inactive, and a tab
      cannot change without bringing the app back;
   4. reads the host clock (`mach_absolute_time`) and posts the key down and up to the app's process
      (`CGEventPostToPid`);
   5. waits up to 1 s for the first frame that both changed the typing row and has a display time after the
      press;
   6. records **latency** = display time − press time and **arrival** = the time the frame reached keylat −
      press time;
   7. waits until the typing row has been still for 100 ms, so that a later redraw of this letter (a second
      frame, a suggestion, the cursor) cannot pass for the answer to the next one. If the row keeps changing
      for more than 1 s, the run stops.

   A press with no such frame within 1 s is **lost**; only timed presses are counted. If a frame changed the
   typing row together with something else (the app going inactive in the same moment), the letter may or may
   not have shown: keylat does not erase it, since a Backspace for a letter that never showed would take a
   character of the person's, and says that it may be left. Three lost presses in a
   row stop the run.
8. **Warm-up.** The first `--warmup` letters (10 by default) are typed and timed but not recorded. The first
   presses after a pause wake caches and clocks, both in the app and in macOS.
9. **Erasing.** After `--line` letters (40 by default), and whenever the run ends, keylat erases the letters
   with Backspace, waiting up to 1 s for each to change the row and then for the row to be still for 100 ms, as
   after a letter. It erases only letters that showed, so it never takes away more than it typed; a lost
   letter that shows later stays. Erasing also happens when the run stops early: after Ctrl-C, when another
   app came to the front, or on an error. The keys go to the measured app's process, not to the app in front.
   Before each Backspace keylat checks that the window has not changed outside the typing row (see step 7.3)
   and that no other window of the app has become its front window: the app
   sends key presses there. If one has, keylat stops erasing and says how many of its letters are left. A
   measured window that only left the screen (another desktop, the app hidden) is erased all the same; it
   sends no frames then, so keylat does not wait for them and presses Backspace every 20 ms. A closed window is
   not erased: its letters went with it, and the Backspaces would reach whatever window the app shows next.

The summary gives min, median (p50), mean, p90, p99, max and the standard deviation. Percentiles are nearest
rank: p90 is the smallest sample with at least 90% of the samples at or below it. The standard deviation is
over all the samples (the population formula).

## What the number includes

The latency starts when the key event enters the system and ends when the frame with the letter is shown:

| Included | Not included |
|---|---|
| delivery of the event to the app | the keyboard: scanning, debouncing, USB or Bluetooth |
| everything the app does: in a terminal, the round trip through the pty, the echo, parsing, drawing | the hardware input path before the window server (the event is posted after it) |
| the app's frame reaching the window server, and compositing | the panel's scan-out and the pixels switching |
| waiting for the display's next refresh | |

So keylat's number is smaller than the full "keyboard to photon" latency, by a roughly constant amount for a
given Mac and keyboard. That amount is the same for every app, so differences between apps are still fair.

## Precision

- **Refresh steps.** Frames reach the screen only at display refreshes: every 8.3 ms at 120 Hz, every 16.7 ms
  at 60 Hz. A single sample is therefore rounded up to a refresh. Because presses land at random points of the
  cycle, the mean over hundreds of presses is not rounded, and it is the number to compare.
- **Variable refresh (ProMotion).** On displays with a variable refresh rate, macOS lowers the rate when little
  changes on screen, and this changes the latency. To compare runs, set a fixed refresh rate in System Settings
  → Displays, or at least use the same setting for every run.
- **The capture's own load.** keylat copies and compares each frame on its own thread. It does this only when
  the window changes, about once per press. To keep its load away from the measured app, measure in a window
  of moderate size.
- **The display time.** keylat trusts the display time ScreenCaptureKit gives each frame. The self-test checks
  that differences in it are right, not where it lies in absolute terms.

## The self-test

`keylat selftest` checks the whole chain against a known answer. Its bait window draws a black block for each
key press, through ordinary AppKit drawing. It runs twice:

1. the block is drawn at once;
2. the block is drawn `--delay` ms later (50 by default). A timer wakes the bait 20 ms early and the rest is
   waited out on the clock, because timers fire up to several milliseconds late.

keylat measures both. The difference between the two means must equal the delay within 3 ms. If keylat
mistimed the presses or the frames, the difference would be off.

The self-test checks *differences*, which is what comparing apps needs. It cannot see:

- a constant offset common to every measurement: for example, if the display time marked compositing rather
  than scan-out, or if the time a frame reached keylat were used instead of its display time;
- mistakes in picking frames that affect both runs alike: the bait draws exactly one frame per press, so late
  redraws (step 7.7) never happen in it. The tests of the algorithm cover these cases with a scripted window.

The table above lists what is outside the number.

## Why not Typometer

Typometer does the same in principle, but it is a Java program, and it reads the screen through Java's
`Robot`. keylat uses ScreenCaptureKit instead: frames come with display times from the window server, and only
the measured window is read. It needs nothing besides the binary.
