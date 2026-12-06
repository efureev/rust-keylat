//! Every `unsafe` block and impl in the sources carries a `SAFETY:` comment, as
//! docs/architecture.md promises: on its line or in the comment lines just above the
//! statement it is in.

use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_unsafe_block_says_why_it_is_sound() {
    let mut files = Vec::new();
    for dir in ["src", "tests"] {
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join(dir), &mut files);
    }
    let mut missing = Vec::new();
    for file in files
        .into_iter()
        .filter(|f| !f.ends_with("tests/safety.rs"))
    {
        let text = std::fs::read_to_string(&file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let code = line.split("//").next().unwrap();
            if !(code.contains("unsafe {") || code.contains("unsafe impl")) {
                continue;
            }
            // Back to the start of the statement: up to 8 lines, stopping after a line
            // that ends another statement or opens a block.
            let mut found = line.contains("SAFETY:");
            for prev in lines[..i].iter().rev().take(8) {
                if prev.contains("SAFETY:") {
                    found = true;
                    break;
                }
                let t = prev.trim();
                if t.is_empty() || t.ends_with(';') || t.ends_with('{') || t.ends_with('}') {
                    break;
                }
            }
            if !found {
                missing.push(format!("{}:{}: {}", file.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "unsafe without SAFETY:\n{}",
        missing.join("\n")
    );
}
