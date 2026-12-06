//! The binary's command line, without a screen: what CI can run.

use std::process::{Command, Output};

fn keylat(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_keylat"))
        .args(args)
        .output()
        .expect("keylat runs")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn without_a_command_it_prints_the_usage_and_exits_with_2() {
    let o = keylat(&[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("keylat: no command"), "{}", stderr(&o));
    assert!(stderr(&o).contains("usage:"), "{}", stderr(&o));
}

#[test]
fn a_wrong_argument_is_named_and_exits_with_2() {
    let o = keylat(&["measure", "--app", "Ghostty", "--samples", "many"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(
        stderr(&o).contains("--samples: not a number: \"many\""),
        "{}",
        stderr(&o)
    );
}

#[test]
fn measure_names_what_stops_it() {
    // Without the permissions keylat says which are missing; with them, it looks for the app.
    let o = keylat(&[
        "measure",
        "--app",
        "keylat-test-no-such-app",
        "--samples",
        "1",
    ]);
    assert_eq!(o.status.code(), Some(1));
    let e = stderr(&o);
    assert!(
        e.contains("macOS does not allow it yet")
            || e.contains("no app named keylat-test-no-such-app"),
        "{e}"
    );
}

#[test]
fn check_reports_both_permissions() {
    let o = keylat(&["check"]);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[0].starts_with("Screen Recording: "), "{out}");
    assert!(
        lines[1].starts_with("Accessibility (post key events): "),
        "{out}"
    );
}
