//! The `metadata_json` archive-read guard (#7585, epic #7575).
//!
//! Owner decision (2026-12-20, #7575): ComicVine data lives once, in typed
//! tables. `external_identities.metadata_json` stays only as an archive of
//! raw provider data that no hot-path query reads. This module is the CI
//! guard for that decision: a pure source-scan unit test (no database) that
//! fails when a production SQL read of `metadata_json` is unmarked.
//!
//! # The rule
//!
//! Every SQL string literal under `src/` that reads `metadata_json` must
//! carry the marker `metadata-json-archive-read: <reason>` next to the read:
//!
//! - as a `--` SQL comment line inside the string (the `comicvine_issue.rs`
//!   convention), or
//! - as a `//` comment line in the attribution zone above the string: the
//!   run of blank, comment and query-plumbing lines (`let row = conn`,
//!   `.query_opt(`, `format!(`, …) directly above the string's opening line
//!   (the `reader_context.rs` convention).
//!
//! The marker must carry a non-empty reason on the same line: an archive
//! read is an explicit documented exemption, never a silent default.
//!
//! # Scope
//!
//! - Production read statements. Write statements (`INSERT INTO`,
//!   `UPDATE ... SET`, `DELETE FROM`, upserts) own the archive dual-write
//!   path (owner migration rule, 2026-12-20) and are out of scope; this
//!   marker documents archive reads, not writes.
//! - Test-only files (`*_tests.rs`, `tests.rs`, `test_*.rs`, `tests/`,
//!   `test_support/`) and `#[cfg(test)]` module bodies are out of scope:
//!   they never compile into the production binary, so they are not hot
//!   paths, and their `metadata_json` strings are fixture seeds and
//!   assertions over them.
//! - This module's own file and its `fixtures` submodule are excluded:
//!   their fixtures must contain the unmarked reads the guard exists to
//!   catch.
//!
//! The marker lives next to the code it describes, so parallel PRs never
//! edit a shared allowlist (AGENTS.md "Design for parallel work").
//! Fixture sources and the rule's negative controls live in [`fixtures`].

use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

use regex::Regex;

#[cfg(test)]
mod fixtures;

/// The token every archive-read marker must carry.
const MARKER: &str = "metadata-json-archive-read:";

/// A string literal found in Rust source, with its physical line span.
///
/// Line continuations (`\` at end of line) are recorded as `\n` inside the
/// content so content line offsets map to physical lines.
struct StrLiteral {
    /// 1-based line of the opening quote.
    start_line: usize,
    /// The literal's content: quotes stripped, escapes kept as written,
    /// line continuations recorded as `\n`.
    content: String,
}

/// One unmarked archive read: the 1-based line and the trimmed source line.
type Hit = (usize, String);

/// Extract every string literal (raw and normal) from Rust source.
///
/// Comments (line and nested block), char literals and lifetimes are
/// skipped. Normal-string escapes do not close the string; a `\` directly
/// before a newline is a Rust line continuation. Also returns one masked
/// line per physical line with comments and string contents blanked, for
/// brace matching that ignores code inside strings and comments.
fn lex(text: &str) -> (Vec<StrLiteral>, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut line_of = Vec::with_capacity(chars.len() + 1);
    let mut line = 1usize;
    for &c in &chars {
        line_of.push(line);
        if c == '\n' {
            line += 1;
        }
    }
    line_of.push(line);
    let n = chars.len();
    let mut out = Vec::new();
    let mut blank = vec![false; n];
    let mut i = 0usize;
    while i < n {
        if chars[i] == '/' && i + 1 < n && chars[i + 1] == '/' {
            while i < n && chars[i] != '\n' {
                blank[i] = true;
                i += 1;
            }
        } else if chars[i] == '/' && i + 1 < n && chars[i + 1] == '*' {
            let mut depth = 1usize;
            i += 2;
            while i < n && depth > 0 {
                blank[i] = true;
                if chars[i] == '/' && i + 1 < n && chars[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && i + 1 < n && chars[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if chars[i] == 'r' && i + 1 < n && (chars[i + 1] == '"' || chars[i + 1] == '#') {
            let mut j = i + 1;
            let mut hashes = 0usize;
            while j < n && chars[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && chars[j] == '"' {
                let start = j + 1;
                let mut close = None;
                let mut k = start;
                while k < n {
                    if chars[k] == '"' {
                        let mut h = 0;
                        while h < hashes && k + 1 + h < n && chars[k + 1 + h] == '#' {
                            h += 1;
                        }
                        if h >= hashes {
                            close = Some(k);
                            break;
                        }
                    }
                    k += 1;
                }
                if let Some(close) = close {
                    for b in &mut blank[start..close] {
                        *b = true;
                    }
                    out.push(StrLiteral {
                        start_line: line_of[start],
                        content: chars[start..close].iter().collect(),
                    });
                    i = close + 1 + hashes;
                    continue;
                }
            }
            i += 1;
        } else if chars[i] == '"' {
            let start_line = line_of[i];
            let mut j = i + 1;
            let mut content = String::new();
            let mut closed = false;
            while j < n {
                match chars[j] {
                    '\\' if j + 1 < n && chars[j + 1] == '\n' => {
                        content.push('\n');
                        j += 2;
                        while j < n && (chars[j] == ' ' || chars[j] == '\t') {
                            j += 1;
                        }
                    }
                    '\\' if j + 1 < n => j += 2,
                    '"' => {
                        closed = true;
                        break;
                    }
                    c => {
                        content.push(c);
                        j += 1;
                    }
                }
            }
            if closed {
                for b in &mut blank[i..=j] {
                    *b = true;
                }
                out.push(StrLiteral {
                    start_line,
                    content,
                });
                i = j + 1;
            } else {
                break;
            }
        } else if chars[i] == '\'' {
            // Char literal or lifetime; never a string for this scanner.
            if i + 2 < n && chars[i + 1] == '\\' {
                let mut k = i + 3;
                while k < n && chars[k] != '\'' {
                    k += 1;
                }
                i = if k < n { k + 1 } else { n };
            } else if i + 2 < n && chars[i + 2] == '\'' {
                i += 3;
            } else {
                i += 1;
                while i < n && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    let mut masked: Vec<String> = Vec::new();
    let mut cur = String::new();
    for (idx, &c) in chars.iter().enumerate() {
        if c == '\n' {
            masked.push(std::mem::take(&mut cur));
        } else if blank[idx] {
            cur.push(' ');
        } else {
            cur.push(c);
        }
    }
    masked.push(cur);
    (out, masked)
}

/// 1-based inclusive line ranges of `#[cfg(test)] mod ... { ... }` bodies.
fn cfg_test_module_ranges(masked: &[String]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < masked.len() {
        if masked[i].trim() != "#[cfg(test)]" {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < masked.len()
            && (masked[j].trim().starts_with("#[") || masked[j].trim().is_empty())
        {
            j += 1;
        }
        let is_mod = masked
            .get(j)
            .map(|l| {
                let t = l.trim();
                t.starts_with("mod ")
                    || t.starts_with("pub mod ")
                    || t.starts_with("pub(crate) mod ")
            })
            .unwrap_or(false);
        i += 1;
        if !is_mod {
            continue;
        }
        let mut open = None;
        let mut k = j;
        while k < j + 5 && k < masked.len() {
            if let Some(pos) = masked[k].find('{') {
                open = Some((k, pos));
                break;
            }
            if masked[k].trim_end().ends_with(';') {
                break;
            }
            k += 1;
        }
        let Some((open_line, open_pos)) = open else {
            continue;
        };
        let mut depth = 0i32;
        let mut close = None;
        'outer: for (m, line) in masked.iter().enumerate().skip(open_line) {
            let from = if m == open_line { open_pos } else { 0 };
            for c in line.chars().skip(from) {
                if c == '{' {
                    depth += 1;
                } else if c == '}' {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(m);
                        break 'outer;
                    }
                }
            }
        }
        if let Some(c) = close {
            ranges.push((open_line + 1, c + 1));
        }
    }
    ranges
}

/// Test-only sources by naming convention: they never compile into the
/// production binary and seed their own archive fixtures.
fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name.ends_with("_tests.rs") || name == "tests.rs" || name.starts_with("test_") {
        return true;
    }
    path.components()
        .any(|c| matches!(c, Component::Normal(s) if s == "tests" || s == "test_support"))
}

/// True when the line carries the marker with a non-empty reason.
fn has_marker(line: &str) -> bool {
    match line.find(MARKER) {
        Some(pos) => !line[pos + MARKER.len()..].trim().is_empty(),
        None => false,
    }
}

/// Query-plumbing lines between a query call and its SQL string.
fn is_query_plumbing(trimmed: &str) -> bool {
    if trimmed == "format!(" || trimmed.ends_with("!(") {
        return true;
    }
    if trimmed.ends_with('(')
        && (trimmed.contains("query") || trimmed.contains("fetch") || trimmed.contains("execute"))
    {
        return true;
    }
    static BARE: OnceLock<Regex> = OnceLock::new();
    static MATCH_CALL: OnceLock<Regex> = OnceLock::new();
    let bare = BARE.get_or_init(|| {
        Regex::new(r"^let\s+\w+\s*(?::\s*[\w<>\[\]()., ]+)?=\s*[\w.:]+$").expect("valid regex")
    });
    let match_call = MATCH_CALL.get_or_init(|| {
        Regex::new(r"^let\s+\w+\s*(?::\s*[\w<>\[\]()., ]+)?=\s*match\b[\w.:<>\s]*\($")
            .expect("valid regex")
    });
    bare.is_match(trimmed) || match_call.is_match(trimmed)
}

/// True when a marker line sits in the attribution zone above the SQL
/// string opening at `start_line` (1-based): the contiguous run of blank,
/// comment and query-plumbing lines directly above it, at most 10 lines.
fn attribution_zone_marked(lines: &[&str], start_line: usize) -> bool {
    let mut idx = start_line as isize - 2;
    let mut walked = 0;
    while idx >= 0 && walked < 10 {
        let line = lines[idx as usize];
        if has_marker(line) {
            return true;
        }
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
            || trimmed.starts_with("--")
            || is_query_plumbing(trimmed)
        {
            walked += 1;
            idx -= 1;
            continue;
        }
        return false;
    }
    false
}

fn is_sql_literal(content: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)\b(SELECT|INSERT|UPDATE|DELETE|ON\s+CONFLICT|RETURNING)\b")
            .expect("valid regex")
    });
    re.is_match(content)
}

fn is_write_statement(content: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r#"(?i)(INSERT\s+INTO|DELETE\s+FROM|DO\s+UPDATE\s+SET|ON\s+CONFLICT|UPDATE\s+[\w."]+(?:\s+\w+)?\s+SET)"#,
        )
        .expect("valid regex")
    });
    re.is_match(content)
}

/// Scan one Rust source file's text; return unmarked archive reads as
/// (line, source line) hits.
fn scan_source(text: &str) -> Vec<Hit> {
    let lines: Vec<&str> = text.split('\n').collect();
    let (literals, masked) = lex(text);
    let ranges = cfg_test_module_ranges(&masked);
    let mut hits = Vec::new();
    for lit in &literals {
        if !lit.content.contains("metadata_json") {
            continue;
        }
        if ranges
            .iter()
            .any(|&(a, b)| lit.start_line >= a && lit.start_line <= b)
        {
            continue;
        }
        if !is_sql_literal(&lit.content) || is_write_statement(&lit.content) {
            continue;
        }
        if lit.content.lines().any(has_marker) {
            continue;
        }
        if attribution_zone_marked(&lines, lit.start_line) {
            continue;
        }
        let offset = lit
            .content
            .lines()
            .position(|l| l.contains("metadata_json"))
            .unwrap_or(0);
        hits.push((
            lit.start_line + offset,
            lines[lit.start_line + offset - 1].to_string(),
        ));
    }
    hits
}

/// The guard module's own sources: fixtures inside them must contain the
/// unmarked reads the guard exists to catch.
fn is_guard_source(path: &Path) -> bool {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let guard_file = src_root.join("metadata_json_archive_read_guard.rs");
    let guard_dir = src_root.join("metadata_json_archive_read_guard");
    let Ok(canon) = path.canonicalize() else {
        return false;
    };
    canon == guard_file.canonicalize().unwrap_or(guard_file)
        || canon.starts_with(guard_dir.canonicalize().unwrap_or(guard_dir))
}

/// Scan every production `.rs` file under the crate's `src/` directory.
fn scan_tree() -> Vec<(String, Hit)> {
    let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src_root];
    let mut files: Vec<PathBuf> = Vec::new();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut out = Vec::new();
    for path in &files {
        if is_guard_source(path) || is_test_file(path) {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let rel = path
            .strip_prefix(Path::new(env!("CARGO_MANIFEST_DIR")))
            .unwrap_or(path)
            .display()
            .to_string();
        for hit in scan_source(&text) {
            out.push((rel.clone(), hit));
        }
    }
    out
}

#[test]
fn every_production_sql_read_of_metadata_json_is_marked() {
    let violations = scan_tree();
    assert!(
        violations.is_empty(),
        "unmarked metadata_json archive reads found (#7585 guard):\n{}\n\n\
         Every production SQL read of external_identities.metadata_json must\n\
         carry `metadata-json-archive-read: <reason>` either as a `--` comment\n\
         line inside the SQL string or as a `//` comment line in the comment\n\
         or query-plumbing lines directly above the SQL string. Archive writes\n\
         (INSERT/UPDATE/upsert) and test-only code are out of scope. See\n\
         docs/DATABASE_DEFAULTS_ADR.md and epic #7575.",
        violations
            .iter()
            .map(|(file, (line, src))| format!("  {file}:{line}: {}", src.trim()))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
