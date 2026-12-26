#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Guard: list endpoints page with keyset cursors, never offsets (#7608).
//!
//! Offset paging rereads every skipped row on each page, gets slower the
//! deeper a reader goes, and skips or repeats rows when data changes between
//! pages. This test scans `src/**/*.rs` and fails on a SQL `OFFSET` or a
//! `.skip(` over an offset value. A line that is not paging carries
//! `// not-pagination: <reason>` on that line or the line above.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MARKER: &str = "// not-pagination:";

/// True when the line is only a comment.
fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with("//")
}

/// True when the line pages by offset: SQL `OFFSET`, or `.skip(` over an offset.
fn pages_by_offset(line: &str) -> bool {
    static SQL_UPPER: OnceLock<Regex> = OnceLock::new();
    static SQL_ANY_CASE: OnceLock<Regex> = OnceLock::new();
    if is_comment(line) {
        return false;
    }
    let code = line.split("//").next().unwrap_or(line);
    let upper = SQL_UPPER.get_or_init(|| Regex::new(r"\bOFFSET\b").expect("pattern"));
    let any_case =
        SQL_ANY_CASE.get_or_init(|| Regex::new(r"(?i)\boffset\s+(\$|\d)").expect("pattern"));
    if upper.is_match(code) || any_case.is_match(code) {
        return true;
    }
    code.match_indices(".skip(").any(|(start, _)| {
        let argument = &code[start + ".skip(".len()..];
        let argument = argument.split(')').next().unwrap_or("");
        argument.to_ascii_lowercase().contains("offset")
    })
}

/// True when the reason marker has a non-empty reason.
fn has_marker(line: &str) -> bool {
    line.split_once(MARKER)
        .is_some_and(|(_, reason)| !reason.trim().is_empty())
}

/// One-based line numbers that page by offset without a marker.
fn violations(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(index, line)| {
            pages_by_offset(line)
                && !has_marker(line)
                && !index
                    .checked_sub(1)
                    .and_then(|above| lines.get(above))
                    .is_some_and(|above| has_marker(above))
        })
        .map(|(index, _)| index + 1)
        .collect()
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir:?}: {error}"));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn no_source_file_pages_by_offset() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    assert!(files.len() > 100, "the scan must see the service sources");
    let mut found = Vec::new();
    for file in files {
        let source = std::fs::read_to_string(&file).expect("source file");
        for line in violations(&source) {
            found.push(format!("{}:{line}", file.display()));
        }
    }
    assert!(
        found.is_empty(),
        "page with a keyset cursor, or mark a line that is not paging with \
         `{MARKER} <reason>`:\n{}",
        found.join("\n")
    );
}

#[test]
fn an_unmarked_offset_fails_and_a_marked_one_passes() {
    let unmarked = "let sql = \"SELECT id FROM issues ORDER BY id LIMIT $1 OFFSET $2\";";
    assert_eq!(violations(unmarked), vec![1]);
    let lowercase = "let sql = \"select id from issues limit $1 offset $2\";";
    assert_eq!(violations(lowercase), vec![1]);
    let skipped = "let page = rows.iter().skip(query.offset).take(limit);";
    assert_eq!(violations(skipped), vec![1]);

    let marked_above = "// not-pagination: fixed sample of the first rows\n\
                        let sql = \"SELECT id FROM issues LIMIT 5 OFFSET 1\";";
    assert!(violations(marked_above).is_empty());
    let marked_inline =
        "let sql = \"SELECT id FROM t OFFSET 1\"; // not-pagination: skips a header row";
    assert!(violations(marked_inline).is_empty());
    let empty_reason = "// not-pagination:\nlet sql = \"SELECT id FROM t OFFSET $1\";";
    assert_eq!(violations(empty_reason), vec![2]);

    let not_paging = "let args: Vec<String> = std::env::args().skip(1).collect();\n\
                      //! No OFFSET skips here.\n\
                      let pixel_offset = 4; // a layout offset, not SQL";
    assert!(violations(not_paging).is_empty());
}
