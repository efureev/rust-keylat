# Comparing terminals

**English** · [Русский](terminals.ru.md)

The order to compare terminal emulators with keylat. Only results taken under the same conditions are
comparable.

## Conditions

- **One Mac, one display.** Do not mix the built-in display and an external one. Keep the refresh rate the same
  for every run, preferably fixed (see [method.md](method.md#precision)).
- **Power and load.** Plug in the power adapter. Quit heavy apps (browsers, IDEs, containers) and wait until the
  Mac is idle. Do not touch it during a run: keylat stops if another app comes to the front.
- **Same window.** Use the same window size in cells (for example 120×40), the same font and font size, and the
  same color theme.
- **`cat` in the window.** The tty echoes the letters, so the shell, its prompt and its plugins stay out of the
  result, and every terminal does the same work. Every letter that showed is erased again, also when the run
  stops early, unless a Backspace could reach something else: another window, tab or pane of the measured app
  in front (a change outside the typing row counts), or the window closed. Then keylat leaves the letters and
  says how many ([method.md](method.md), step 9). A letter drawn together with something else, such as the
  app going inactive, may stay too, and keylat says so (step 7).
- **Cursor blinking off.** A blinking cursor changes the window by itself, and keylat refuses such a window.
- **Self-test first.** Run `keylat selftest` once on that Mac before the comparison.

## Cursor blinking per terminal

| Terminal | Setting |
|---|---|
| Alacritty | `alacritty.toml`: `[cursor]` `blinking = "Never"` |
| Ghostty | `config`: `cursor-style-blink = false` |
| iTerm2 | Settings → Profiles → Text: clear "Blinking cursor" |
| Terminal | Settings → Profiles → Text: clear "Blink cursor" |
| kitty | `kitty.conf`: `cursor_blink_interval 0` |
| WezTerm | `wezterm.lua`: `config.cursor_blink_rate = 0` |
| Ferma | `config.toml`: `cursor_blink = false` (the default) |

These settings change between versions. If keylat says the window changes with no input, check the setting
against the terminal's own documentation.

## A run

```sh
# in the terminal to measure
cat

# in another terminal app, with the permissions (see the README)
keylat measure --app Alacritty --samples 300 --json > alacritty-1.json
```

Measure every terminal three times, in a rotating order: A B C, B C A, C A B. A change in the Mac's state
during the session then spreads over all the terminals instead of falling on one.

## Reporting

For each terminal, give the median and p99 of all its runs together, and the spread between runs. Also give:

- the Mac model, the macOS version and the display with its refresh rate;
- the terminal versions and their non-default settings;
- the keylat version (the commit).

Keep the JSON files: they hold every sample, so others can check the summary or compute their own.
