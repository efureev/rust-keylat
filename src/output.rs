//! The report: a summary for people, JSON for scripts.

use std::fmt::Write;

use crate::measure::Report;
use crate::stats::{Summary, summarize};

fn line(name: &str, s: &Summary) -> String {
    format!(
        "{name:<8} min {:5.1}  p50 {:5.1}  mean {:5.1}  p90 {:5.1}  p99 {:5.1}  max {:5.1}  sd {:4.1}",
        s.min, s.p50, s.mean, s.p90, s.p99, s.max, s.sd
    )
}

pub fn summary(r: &Report) -> String {
    let s = &r.samples;
    let mut out = format!(
        "{} (pid {}), window {:.0}x{:.0} pt at {}x, {} samples, {} lost\n",
        r.app,
        r.pid,
        r.window.0,
        r.window.1,
        r.scale,
        s.latency.len(),
        s.lost
    );
    for (name, xs) in [("screen", &s.latency), ("arrival", &s.arrival)] {
        if let Some(sum) = summarize(xs) {
            let _ = writeln!(out, "{}", line(name, &sum));
        }
    }
    out.push_str(
        "ms from the key press; screen: the frame shown, arrival: the frame reaching keylat\n",
    );
    if s.maybe_left > 0 {
        let _ = writeln!(
            out,
            "note: {} may be left in the measured window",
            crate::measure::letters(s.maybe_left)
        );
    }
    out
}

pub fn json(r: &Report) -> String {
    let list = |xs: &[f64]| {
        xs.iter()
            .map(|x| format!("{x:.3}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"app\":{},\"pid\":{},\"window\":[{},{}],\"scale\":{},\"lost\":{},\"maybe_left\":{},\"latency_ms\":[{}],\"arrival_ms\":[{}]}}",
        string(&r.app),
        r.pid,
        r.window.0,
        r.window.1,
        r.scale,
        r.samples.lost,
        r.samples.maybe_left,
        list(&r.samples.latency),
        list(&r.samples.arrival)
    )
}

/// A JSON string literal.
fn string(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Samples;

    fn report(app: &str) -> Report {
        Report {
            app: app.into(),
            pid: 7,
            window: (800.0, 600.0),
            scale: 2.0,
            samples: Samples {
                latency: vec![10.0, 12.5],
                arrival: vec![11.0, 13.0],
                lost: 1,
                maybe_left: 0,
            },
        }
    }

    #[test]
    fn json_has_every_sample() {
        assert_eq!(
            json(&report("Ghostty")),
            r#"{"app":"Ghostty","pid":7,"window":[800,600],"scale":2,"lost":1,"maybe_left":0,"latency_ms":[10.000,12.500],"arrival_ms":[11.000,13.000]}"#
        );
    }

    #[test]
    fn json_escapes_the_app_name() {
        let expected = String::from(r#"{"app":"a\"b\\c\"#) + "u0001\",";
        assert!(
            json(&report("a\"b\\c\u{1}")).starts_with(&expected),
            "{}",
            json(&report("a\"b\\c\u{1}"))
        );
    }

    #[test]
    fn a_letter_that_may_be_left_is_noted() {
        let mut r = report("Ghostty");
        assert!(!summary(&r).contains("note:"));
        r.samples.maybe_left = 1;
        assert!(
            summary(&r)
                .ends_with("note: 1 letter of keylat's may be left in the measured window\n"),
            "{}",
            summary(&r)
        );
        assert!(json(&r).contains(r#""maybe_left":1,"#));
    }

    #[test]
    fn the_summary_shows_both_distributions() {
        let s = summary(&report("Ghostty"));
        assert!(
            s.starts_with("Ghostty (pid 7), window 800x600 pt at 2x, 2 samples, 1 lost\n"),
            "{s}"
        );
        assert!(
            s.contains("screen   min  10.0  p50  10.0  mean  11.2"),
            "{s}"
        );
        assert!(s.contains("arrival  min  11.0"), "{s}");
    }
}
