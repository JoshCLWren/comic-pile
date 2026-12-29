//! Canonical schema text for the test fixtures, loaded once per process.
//!
//! The concatenated migrations are ~20 MB; re-reading and re-hashing them
//! for every template-name computation cost a measurable slice of every
//! test process's setup. Migration files cannot change while a test
//! process runs, so the loaded schema is cached process-wide.

use super::migration_order;

/// A historical replay binary may pin its process to the schema immediately
/// before a migration. Ordinary binaries always use current canonical schema.
static SCHEMA_CUTOFF: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();

/// Select the schema before `version` for this disposable test process.
///
/// Call this before any test database setup. Every test in the binary must
/// select the same version; a late or conflicting pin fails rather than
/// silently using the wrong schema.
pub fn pin_before_migration(version: u64) {
    assert_eq!(
        *SCHEMA_CUTOFF.get_or_init(|| Some(version)),
        Some(version),
        "historical schema must be selected before test database setup"
    );
}

fn cutoff() -> Option<u64> {
    *SCHEMA_CUTOFF.get_or_init(|| None)
}

pub(super) fn is_current() -> bool {
    cutoff().is_none()
}

pub(super) fn template_name(base: &str, fingerprint: u64) -> String {
    // Keep historical templates out of the current-schema supersession sweep.
    let marker = if is_current() {
        super::TEMPLATE_DB_MARKER
    } else {
        "_hist_tpl_"
    };
    format!("{base}{marker}{fingerprint:016x}")
}

static CANONICAL_SCHEMA_CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The canonical schema, loaded on first use and cached for the process.
pub(super) fn canonical_schema() -> String {
    CANONICAL_SCHEMA_CACHE
        .get_or_init(load_canonical_schema)
        .clone()
}

/// Load the canonical Alembic head schema only when a test actually needs it.
///
/// `V1__baseline.sql` is the original Alembic baseline fixture; later SQL
/// migrations (legacy `V<n>` and unversioned `U<epoch-seconds>`) advance it to
/// the current head. Loading in version order keeps tests aligned with `up`.
fn load_canonical_schema() -> String {
    let migrations_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrate/migrations");
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&migrations_dir)
        .unwrap_or_else(|error| {
            panic!(
                "read migrations directory {}: {error}",
                migrations_dir.display()
            )
        })
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        // `__seed_` migrations only load data, which the test template
        // truncates. The catalog seed is 19 MB of a 20 MB schema, and every
        // test process read and hashed it.
        .filter(|path| !path.to_string_lossy().contains("__seed_"))
        .collect();
    let version = |path: &std::path::PathBuf| {
        path.file_name()
            .and_then(|name| name.to_str())
            .and_then(migration_order::migration_sort_key)
            .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()))
    };
    paths.sort_by_key(version);
    if let Some(cutoff) = cutoff() {
        assert!(
            paths.iter().any(|path| version(path) == cutoff),
            "historical cutoff migration {cutoff} does not exist"
        );
        paths.retain(|path| version(path) < cutoff);
    }
    assert!(
        !paths.is_empty(),
        "no migration SQL files found in {}",
        migrations_dir.display()
    );
    let mut schema = String::new();
    for path in paths {
        let sql = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "read canonical schema migration {}: {error}",
                path.display()
            )
        });
        schema.push_str(&sql);
        if !sql.ends_with('\n') {
            schema.push('\n');
        }
    }
    schema
}
