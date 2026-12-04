//! Split fixture loading and drift messages for the schema guard.
//!
//! The V12 global ComicVine units live in a second fixture so one file cannot
//! breach the file-size ratchet. Both files are read as one logical fixture.

use super::{normalize_schema_dump, split_sql_units, strip_named_not_null_constraints};

fn fixture_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../roll-service/tests/fixtures/schema/public_schema.sql")
}

/// The V12 global ComicVine units live in their own fixture so the general
/// schema dump stays within the file-size ratchet. Both files are read as one
/// logical fixture by the drift guard.
fn fixture_extension_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../roll-service/tests/fixtures/schema/public_schema_v12_global_mappings.sql")
}

fn fixture_paths() -> [std::path::PathBuf; 2] {
    [fixture_path(), fixture_extension_path()]
}

const GLOBAL_MAPPING_OBJECTS: [&str; 5] = [
    "comicvine_canonical_aliases",
    "comicvine_global_corrections",
    "comicvine_global_mappings",
    "comicvine_global_mapping_coverage",
    "comicvine_mapping_conflicts",
];

fn is_global_mapping_unit(unit: &str) -> bool {
    GLOBAL_MAPPING_OBJECTS
        .iter()
        .any(|name| unit.contains(name))
}

fn fixture_text(units: &[String]) -> String {
    let mut out = units.join("\n\n");
    out.push('\n');
    out
}

pub(super) fn read_expected_fixture() -> String {
    let mut combined = String::new();
    for path in fixture_paths() {
        let raw = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "read schema fixture {}: {error}\n\
                 Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
                 cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture",
                path.display()
            )
        });
        combined.push_str(&strip_named_not_null_constraints(&raw));
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    // Sort the combined units exactly like a freshly dumped schema so splitting
    // one logical fixture across files does not change drift detection.
    normalize_schema_dump(&combined)
}

fn write_schema_fixtures(actual: &str) {
    let mut base_units = Vec::new();
    let mut global_units = Vec::new();
    for unit in split_sql_units(actual) {
        let trimmed = unit.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_global_mapping_unit(trimmed) {
            global_units.push(trimmed.to_owned());
        } else {
            base_units.push(trimmed.to_owned());
        }
    }
    for (path, units) in [
        (fixture_path(), base_units),
        (fixture_extension_path(), global_units),
    ] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, fixture_text(&units)).unwrap();
        eprintln!("updated schema fixture at {}", path.display());
    }
}

pub(super) fn assert_schema_matches_fixture(actual: &str) {
    if std::env::var_os("UPDATE_SCHEMA_FIXTURE").is_some() {
        write_schema_fixtures(actual);
        return;
    }
    let expected = read_expected_fixture();
    if actual == expected {
        return;
    }
    let diff = first_diff_context(&expected, actual);
    panic!(
        "migrations and committed schema fixture diverged.\n\
         Fixtures: {} and {}\n\
         Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
         cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture\n\n\
         {diff}",
        fixture_path().display(),
        fixture_extension_path().display()
    );
}

fn first_diff_context(expected: &str, actual: &str) -> String {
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
    out.push_str("--- expected fixture\n");
    for (n, line) in exp[start..end_exp].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out.push_str("+++ actual migrated schema\n");
    for (n, line) in act[start..end_act].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out
}
