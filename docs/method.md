# How keylat measures

**English** · [Русский](method.ru.md)

keylat answers one question: after a key is pressed, how long until the letter is on screen? This document
describes what it does step by step, what the number includes, and how far it can be trusted.

## One run

1. **The window.** keylat takes the app's largest window that is on screen at the normal window level. The app
   is given by name, bundle identifier or process id.
2. **The front.** keylat brings the app to the front through Launch Services (`open -a`), the way the Dock
   does. Since macOS 14, an app that is not in front can ask for activation but cannot take it.
3. **The capture.** keylat starts a ScreenCaptureKit stream of that one window:
   - at its full pixel size, in BGRA;
   - with a minimum frame interval of 1 ms, so the display alone limits the rate;
   - without the mouse pointer or the window shadow.

   For every new frame, keylat copies the pixels and compares them with the frame before. It keeps two things:
   the rectangle that changed and the frame's display time (`SCStreamFrameInfoDisplayTime`, in host-time
   ticks).
4. **The quiet check.** For 1.5 s keylat types nothing and watches. If the window changes anyway (a blinking
   cursor, a clock, an animation), the run stops: such changes could not be told apart from the letters.
5. **The typing row.** keylat types one letter and collects what changes during 300 ms. The rows that changed,
   with 4 points to spare above and below, become the typing row. Then it erases the letter. This first letter
   must change only the typing row: anything else it changes widens the row.
6. **The timed letters.** For each letter, keylat:
   1. waits a random 10–39 ms, so presses land at random points of the display's refresh cycle;
   2. checks that the app is still in front, and stops the run otherwise;
   3. drops the frames that have already arrived;
   4. reads the host clock (`mach_absolute_time`) and posts the key down and up to the app's process
      (`CGEventPostToPid`);
   5. waits up to 1 s for the first frame that both changed the typing row and has a display time after the
      press;
   6. records **latency** = display time − press time and **arrival** = the time the frame reached keylat −
      press time;
   7. lets the window settle for 40 ms.

   A press with no such frame within 1 s is **lost**. Three lost presses in a row stop the run.
7. **Warm-up.** The first `--warmup` letters (10 by default) are typed and timed but not recorded. The first
   presses after a pause wake caches and clocks, both in the app and in macOS.
8. **Erasing.** After `--line` letters (40 by default), and at the end of the run, keylat erases the letters
   with Backspace. It waits for each erase to show before the next one.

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
  this.

## The self-test

`keylat selftest` checks the whole chain against a known answer. Its bait window draws a black block for each
key press, through ordinary AppKit drawing. It runs twice:

1. the block is drawn at once;
2. the block is drawn `--delay` ms later (50 by default). A timer wakes the bait 8 ms early and the rest is waited
   out on the clock, because timers fire up to a few milliseconds late.

keylat measures both. The difference between the two means must equal the delay within 3 ms. If keylat
mistimed the presses or the frames, or picked the wrong frames, the difference would be off.

The self-test checks *differences*, which is what comparing apps needs. A constant offset common to every
measurement, for example if the display time marked compositing rather than scan-out, would not show in it.
The table above lists what is outside the number.

## Why not Typometer

Typometer does the same in principle, but it is a Java program, and it reads the screen through Java's
`Robot`. keylat uses ScreenCaptureKit instead: frames come with display times from the window server, and only
the measured window is read. It needs nothing besides the binary.
