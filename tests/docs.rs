//! The documents: every English one has a Russian twin and back, and every relative
//! link points at a file that exists.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Russian-only working files: instructions for the reviewer, not documentation.
const RUSSIAN_ONLY: &[&str] = &["REVIEW.md"];

fn documents() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [root(), root().join("docs")] {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if path.extension().is_some_and(|e| e == "md") && !RUSSIAN_ONLY.contains(&name) {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn twin(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap().to_str().unwrap();
    let other = match name.strip_suffix(".ru.md") {
        Some(base) => format!("{base}.md"),
        None => name.replace(".md", ".ru.md"),
    };
    path.with_file_name(other)
}

#[test]
fn every_document_has_both_languages() {
    let missing: Vec<_> = documents()
        .iter()
        .map(|d| twin(d))
        .filter(|t| !t.exists())
        .collect();
    assert!(missing.is_empty(), "missing: {missing:?}");
}

#[test]
fn relative_links_point_at_files_that_exist() {
    let mut broken = Vec::new();
    for doc in documents() {
        let text = std::fs::read_to_string(&doc).unwrap();
        for (i, _) in text.match_indices("](") {
            let rest = &text[i + 2..];
            let target = &rest[..rest.find(')').unwrap_or(rest.len())];
            if target.contains("://") || target.starts_with('#') || target.starts_with("mailto:") {
                continue;
            }
            let file = target.split('#').next().unwrap();
            if !doc.parent().unwrap().join(file).exists() {
                broken.push(format!("{}: {target}", doc.display()));
            }
        }
    }
    assert!(broken.is_empty(), "broken links: {broken:#?}");
}
