//! Split schema-fixture support for the V12 global-mapping objects (#6201).
//!
//! The shared public-schema fixture is at its file-size ratchet cap, so the
//! objects added by V12 live in their own fixture. Both files are normalized
//! and sorted together before comparison with a fresh migration dump.

/// Path to the second fixture holding the V12 global-mapping units.
fn v12_path() -> std::path::PathBuf {
    crate::fixture_path().with_file_name("global_comicvine_mappings.sql")
}

fn read_file(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| {
        panic!(
            "read schema fixture {}: {error}\n\
             Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
             cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture",
            path.display()
        )
    })
}

fn is_v12_unit(unit: &str) -> bool {
    [
        "comicvine_global_mappings",
        "comicvine_canonical_aliases",
        "comicvine_mapping_conflicts",
        "comicvine_global_corrections",
        "refresh_comicvine_global_mappings",
        "comicvine_global_mapping_coverage",
    ]
    .iter()
    .any(|key| unit.contains(key))
}

/// Expected normalized dump assembled from both committed fixtures.
pub fn expected() -> String {
    crate::normalize_schema_dump(&format!(
        "{}\n{}",
        read_file(&crate::fixture_path()),
        read_file(&v12_path())
    ))
}

/// Regenerate both fixtures from a fresh normalized migration dump.
pub fn write_split(actual: &str) {
    let mut main: Vec<String> = Vec::new();
    let mut v12: Vec<String> = Vec::new();
    for unit in crate::split_sql_units(actual) {
        let trimmed = unit.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_v12_unit(trimmed) {
            v12.push(trimmed.to_string());
        } else {
            main.push(trimmed.to_string());
        }
    }
    for (path, units) in [(crate::fixture_path(), main), (v12_path(), v12)] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, format!("{}\n", units.join("\n\n"))).unwrap();
        eprintln!("updated schema fixture at {}", path.display());
    }
}
