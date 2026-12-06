//! The command line.

use std::path::PathBuf;

use crate::bait::LINE as BAIT_LINE;
use crate::measure::{MAX_LINE, Settings};

/// The most presses one run times: about five hours of typing.
const MAX_SAMPLES: usize = 100_000;
const MAX_WARMUP: usize = 10_000;

pub const USAGE: &str = "\
keylat: time from a key press to the letter on screen, for any macOS window

usage:
  keylat measure (--app NAME | --pid PID) [--samples N] [--warmup N] [--line N] [--json]
  keylat selftest [--delay MS] [--samples N] [--warmup N] [--line N]
  keylat check [--request]

measure  types letters into the app's front window and erases them again. Run cat
         (or an empty shell prompt) in it, turn off cursor blinking, leave the Mac alone.
selftest measures keylat's own bait window with no delay and with --delay (50 ms):
         the two must differ by the delay.
check    whether macOS lets the terminal running keylat capture the screen (Screen
         Recording) and press keys (Accessibility); --request asks for what is missing.
";

#[derive(Debug, PartialEq)]
pub enum App {
    Name(String),
    Pid(i32),
}

#[derive(Debug, PartialEq)]
pub enum Command {
    Measure {
        app: App,
        settings: Settings,
        json: bool,
    },
    Selftest {
        delay: f64,
        settings: Settings,
    },
    Check {
        request: bool,
    },
    /// keylat's own bait window, started by `selftest`.
    Bait {
        delay: f64,
        pid_file: Option<PathBuf>,
    },
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let (command, rest) = args.split_first().ok_or("no command")?;
    let mut flags = Flags {
        args: rest.iter().cloned().map(Some).collect(),
    };
    let command = match command.as_str() {
        "measure" => {
            let app = match (flags.value("--app"), flags.number::<i32>("--pid")?) {
                (Some(name), None) if name.is_empty() => return Err("--app needs a name".into()),
                (Some(name), None) => App::Name(name),
                (None, Some(pid)) => App::Pid(pid),
                (Some(_), Some(_)) => return Err("--app and --pid together".into()),
                (None, None) => return Err("measure needs --app or --pid".into()),
            };
            let settings = settings(&mut flags, 200)?;
            Command::Measure {
                app,
                settings,
                json: flags.switch("--json"),
            }
        }
        "selftest" => {
            let delay = flags.number("--delay")?.unwrap_or(50.0);
            if !(delay > 0.0 && delay < 500.0) {
                return Err(format!("--delay: between 0 and 500 ms, not {delay}"));
            }
            let settings = settings(&mut flags, 100)?;
            if settings.line > BAIT_LINE {
                return Err(format!(
                    "--line: the bait window holds {BAIT_LINE} letters a line"
                ));
            }
            Command::Selftest { delay, settings }
        }
        "check" => Command::Check {
            request: flags.switch("--request"),
        },
        "bait" => Command::Bait {
            delay: flags.number("--delay")?.unwrap_or(0.0),
            pid_file: flags.value("--pid-file").map(PathBuf::from),
        },
        other => return Err(format!("unknown command: {other}")),
    };
    flags.done()?;
    Ok(command)
}

fn settings(flags: &mut Flags, samples: usize) -> Result<Settings, String> {
    let s = Settings {
        samples: flags.number("--samples")?.unwrap_or(samples),
        warmup: flags.number("--warmup")?.unwrap_or(10),
        line: flags.number("--line")?.unwrap_or(40),
    };
    if s.samples == 0 || s.line == 0 {
        return Err("--samples and --line: at least 1".into());
    }
    if s.line > MAX_LINE {
        return Err(format!("--line: at most {MAX_LINE}"));
    }
    if s.samples > MAX_SAMPLES || s.warmup > MAX_WARMUP {
        return Err(format!(
            "--samples: at most {MAX_SAMPLES}; --warmup: at most {MAX_WARMUP}"
        ));
    }
    Ok(s)
}

/// `--name value` pairs and `--switch` flags; each is taken once, and leftovers are errors.
struct Flags {
    args: Vec<Option<String>>,
}

impl Flags {
    fn take(&mut self, name: &str) -> Option<usize> {
        let i = self.args.iter().position(|a| a.as_deref() == Some(name))?;
        self.args[i] = None;
        Some(i)
    }

    fn switch(&mut self, name: &str) -> bool {
        self.take(name).is_some()
    }

    fn value(&mut self, name: &str) -> Option<String> {
        let i = self.take(name)?;
        // A flag after a flag is not its value: `--app --json` is an --app with no name.
        let next = self
            .args
            .get_mut(i + 1)
            .filter(|a| a.as_deref().is_some_and(|a| !a.starts_with("--")));
        Some(next.and_then(Option::take).unwrap_or_default())
    }

    fn number<T: std::str::FromStr>(&mut self, name: &str) -> Result<Option<T>, String> {
        match self.value(name) {
            None => Ok(None),
            Some(v) => v
                .parse()
                .map(Some)
                .map_err(|_| format!("{name}: not a number: {v:?}")),
        }
    }

    fn done(self) -> Result<(), String> {
        match self.args.into_iter().flatten().next() {
            Some(a) => Err(format!("unknown argument: {a}")),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Command, String> {
        super::parse(
            &line
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn measure_by_name_with_the_defaults() {
        let c = parse("measure --app Ghostty").unwrap();
        let expected = Settings {
            samples: 200,
            warmup: 10,
            line: 40,
        };
        assert_eq!(
            c,
            Command::Measure {
                app: App::Name("Ghostty".into()),
                settings: expected,
                json: false
            }
        );
    }

    #[test]
    fn measure_by_pid_with_every_option() {
        let c = parse("measure --json --line 20 --pid 42 --samples 500 --warmup 0").unwrap();
        let expected = Settings {
            samples: 500,
            warmup: 0,
            line: 20,
        };
        assert_eq!(
            c,
            Command::Measure {
                app: App::Pid(42),
                settings: expected,
                json: true
            }
        );
    }

    #[test]
    fn measure_needs_exactly_one_app() {
        assert!(parse("measure").unwrap_err().contains("--app or --pid"));
        assert!(
            parse("measure --app A --pid 1")
                .unwrap_err()
                .contains("together")
        );
    }

    #[test]
    fn selftest_defaults_and_its_delay() {
        let c = parse("selftest").unwrap();
        let expected = Settings {
            samples: 100,
            warmup: 10,
            line: 40,
        };
        assert_eq!(
            c,
            Command::Selftest {
                delay: 50.0,
                settings: expected
            }
        );
        assert!(matches!(
            parse("selftest --delay 20").unwrap(),
            Command::Selftest { delay: 20.0, .. }
        ));
        assert!(parse("selftest --delay 0").is_err());
    }

    #[test]
    fn check_and_bait() {
        assert_eq!(parse("check").unwrap(), Command::Check { request: false });
        assert_eq!(
            parse("check --request").unwrap(),
            Command::Check { request: true }
        );
        let c = parse("bait --delay 50 --pid-file /tmp/p").unwrap();
        assert_eq!(
            c,
            Command::Bait {
                delay: 50.0,
                pid_file: Some("/tmp/p".into())
            }
        );
    }

    #[test]
    fn mistakes_are_named() {
        assert_eq!(parse("").unwrap_err(), "no command");
        assert_eq!(parse("run").unwrap_err(), "unknown command: run");
        assert_eq!(
            parse("check --verbose").unwrap_err(),
            "unknown argument: --verbose"
        );
        assert_eq!(
            parse("measure --pid x").unwrap_err(),
            "--pid: not a number: \"x\""
        );
        assert!(
            parse("measure --app A --samples")
                .unwrap_err()
                .contains("--samples: not a number")
        );
        assert!(parse("measure --app A --samples 0").is_err());
        assert_eq!(
            parse("measure --app --json").unwrap_err(),
            "--app needs a name"
        );
        assert!(
            parse("measure --app A --line 201")
                .unwrap_err()
                .contains("at most 200")
        );
        assert!(
            parse("selftest --line 51")
                .unwrap_err()
                .contains("holds 50 letters")
        );
        assert!(parse("selftest --line 50").is_ok());
        assert!(parse("measure --app A --samples 100001").is_err());
        assert!(parse("measure --app A --warmup 10001").is_err());
        assert!(parse("measure --app A --samples 18446744073709551615").is_err());
        assert!(parse("measure --app A --samples 100000 --warmup 10000").is_ok());
    }
}
