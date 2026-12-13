//! pg_dump capture, normalization, and restore helpers for the derived
//! schema determinism check in `tests/runner.rs`.
//!
//! The expected schema is never stored: both dumps compared there come
//! from the same `pg_dump` binary in the same run, so client-version skew
//! cannot flake the comparison. Normalization still canonicalizes the
//! differences that are not schema content (owner/grants/ordering,
//! migration-history tables, version-specific header lines, and pg_dump
//! 18's named NOT NULL constraint form).

/// Dump the whole database schema (not `--schema=public`): the filtered
/// form omits `CREATE EXTENSION`, and the trgm indexes restored in the
/// determinism check need `pg_trgm` to exist first.
pub fn pg_dump_schema(database_url: &str) -> String {
    let output = std::process::Command::new("pg_dump")
        .args([
            "--schema-only",
            "--no-owner",
            "--no-privileges",
            "--dbname",
            database_url,
        ])
        .output()
        .unwrap_or_else(|error| panic!("failed to run pg_dump: {error}"));
    assert!(
        output.status.success(),
        "pg_dump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("pg_dump output is utf-8")
}

/// Canonicalize the inline named `NOT NULL` form emitted by pg_dump 18+
/// (`col type CONSTRAINT name NOT NULL`) to the plain form used by older
/// clients (`col type NOT NULL`). PostgreSQL 18 added named NOT NULL
/// constraints, so without this pass the same migrations produce different
/// normalized dumps depending on the pg_dump client version.
/// CHECK / FK / PK constraints are untouched because their name is not
/// immediately followed by `NOT NULL`.
fn strip_named_not_null_constraints(text: &str) -> String {
    let named_not_null_re =
        regex::Regex::new(r"(?i)\bCONSTRAINT\s+[A-Za-z_][A-Za-z0-9_]*\s+NOT\s+NULL\b").unwrap();
    named_not_null_re.replace_all(text, "NOT NULL").into_owned()
}

pub fn normalize_schema_dump(raw: &str) -> String {
    let set_re = regex::Regex::new(r"^SET\s+").unwrap();
    let set_config_re = regex::Regex::new(r"^SELECT pg_catalog\.set_config\(").unwrap();
    let ext_version_re = regex::Regex::new(
        r"(?i)(CREATE\s+EXTENSION\s+IF\s+NOT\s+EXISTS\s+\w+\s+WITH\s+SCHEMA\s+\w+)(?:\s+VERSION\s+[^;]+)?;",
    )
    .unwrap();
    let owner_comment_re = regex::Regex::new(r"Owner:\s*\S+").unwrap();
    let name_type_re = regex::Regex::new(r"--\s*Name:\s*([^;]+);\s*Type:\s*([^;]+);").unwrap();

    let mut filtered: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("SET ") || set_re.is_match(trimmed) {
            continue;
        }
        if set_config_re.is_match(trimmed) {
            continue;
        }
        if trimmed.starts_with("GRANT ") || trimmed.starts_with("REVOKE ") {
            continue;
        }
        if trimmed.starts_with("ALTER DEFAULT PRIVILEGES") {
            continue;
        }
        if trimmed.starts_with("\\restrict") || trimmed.starts_with("\\unrestrict") {
            continue;
        }
        if trimmed.starts_with("-- Dumped from database version")
            || trimmed.starts_with("-- Dumped by pg_dump version")
            || trimmed == "-- PostgreSQL database dump"
        {
            continue;
        }
        let mut owned = owner_comment_re.replace_all(line, "Owner: -").into_owned();
        if let Some(caps) = ext_version_re.captures(&owned) {
            let replacement = format!("{};", &caps[1]);
            owned = ext_version_re
                .replace(&owned, replacement.as_str())
                .into_owned();
        }
        owned = strip_named_not_null_constraints(&owned);
        filtered.push(owned);
    }

    let units = split_sql_units(&filtered.join("\n"));
    let mut kept: Vec<(String, String, String)> = Vec::new();
    for unit in units {
        let trimmed = unit.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_ignored_schema_unit(trimmed) {
            continue;
        }
        if trimmed.lines().all(|line| {
            let t = line.trim();
            t.is_empty() || t.starts_with("--")
        }) {
            continue;
        }
        let (kind, name) = name_type_key(trimmed, &name_type_re);
        kept.push((kind, name, trimmed.to_string()));
    }
    kept.sort();
    let mut out = kept
        .into_iter()
        .map(|(_, _, unit)| unit)
        .collect::<Vec<_>>()
        .join("\n\n");
    out.push('\n');
    out
}

/// Turn a raw `pg_dump --schema-only` dump into SQL a fresh database can
/// execute over the wire protocol: drop psql meta-command lines
/// (`\restrict`/`\unrestrict`, understood by psql only) and drop
/// session-level `SET`/`set_config` units, which are client-version
/// specific (a pg_dump 17 header sets `transaction_timeout`, which an
/// older server rejects). Everything else — including `SET` clauses that
/// are part of a `CREATE FUNCTION` definition — is kept verbatim, in
/// pg_dump's dependency-safe order.
#[allow(dead_code)] // shared support module: not every includer uses every helper
pub fn runnable_schema_dump(raw: &str) -> String {
    let without_meta_commands: Vec<&str> =
        raw.lines().filter(|line| !line.starts_with('\\')).collect();
    let units = split_sql_units(&without_meta_commands.join("\n"));
    let mut kept: Vec<String> = Vec::new();
    for unit in units {
        let statements: Vec<&str> = unit
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("--"))
            .collect();
        let session_setting = !statements.is_empty()
            && statements.iter().all(|line| {
                line.starts_with("SET ") || line.starts_with("SELECT pg_catalog.set_config(")
            });
        if !session_setting {
            kept.push(unit);
        }
    }
    kept.join("\n")
}

fn is_ignored_schema_unit(unit: &str) -> bool {
    // Ignore migration-history tables and their owned objects deliberately.
    // Match SQL identifiers, not arbitrary substrings.
    let ident_re = regex::Regex::new(r"\b(refinery_schema_history|alembic_version)\b").unwrap();
    ident_re.is_match(unit)
}

fn name_type_key(unit: &str, name_type_re: &regex::Regex) -> (String, String) {
    if let Some(caps) = name_type_re.captures(unit) {
        return (
            caps.get(2).unwrap().as_str().trim().to_string(),
            caps.get(1).unwrap().as_str().trim().to_string(),
        );
    }
    for line in unit.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("--") {
            return ("ZZZ".to_string(), trimmed.chars().take(120).collect());
        }
    }
    ("ZZZ".to_string(), String::new())
}

fn split_sql_units(sql: &str) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut dollar_tag: Option<String> = None;
    let mut in_single = false;

    for line in sql.lines() {
        if current.is_empty() && line.trim().is_empty() {
            continue;
        }
        current.push(line);
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if in_single {
                if bytes[i] == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if let Some(tag) = &dollar_tag {
                if line[i..].starts_with(tag.as_str()) {
                    i += tag.len();
                    dollar_tag = None;
                    continue;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                break;
            }
            if bytes[i] == b'\'' {
                in_single = true;
                i += 1;
                continue;
            }
            if bytes[i] == b'$' {
                if let Some(tag) = parse_dollar_tag(&line[i..]) {
                    i += tag.len();
                    dollar_tag = Some(tag);
                    continue;
                }
            }
            i += 1;
        }
        if dollar_tag.is_none() && !in_single && line.trim_end().ends_with(';') {
            units.push(current.join("\n"));
            current.clear();
        }
    }
    if !current.is_empty() && current.iter().any(|line| !line.trim().is_empty()) {
        units.push(current.join("\n"));
    }
    units
}

fn parse_dollar_tag(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.first().copied()? != b'$' {
        return None;
    }
    if bytes.get(1).copied() == Some(b'$') {
        return Some("$$".to_string());
    }
    let mut end = 1usize;
    while end < bytes.len() {
        let b = bytes[end];
        let ok = b.is_ascii_alphanumeric() || b == b'_';
        if !ok {
            break;
        }
        end += 1;
    }
    if end > 1 && bytes.get(end).copied() == Some(b'$') {
        return Some(s[..=end].to_string());
    }
    None
}

pub fn first_diff_context(expected: &str, actual: &str) -> String {
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = actual.lines().collect();
    let mut i = 0usize;
    while i < exp.len() && i < act.len() && exp[i] == act[i] {
        i += 1;
    }
    let start = i.saturating_sub(3);
    let end_exp = (i + 4).min(exp.len());
    let end_act = (i + 4).min(act.len());
    let mut out = format!("first difference around line {}\n", i + 1);
    out.push_str("--- first migrated schema dump\n");
    for (n, line) in exp[start..end_exp].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out.push_str("+++ restored schema dump\n");
    for (n, line) in act[start..end_act].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out
}
