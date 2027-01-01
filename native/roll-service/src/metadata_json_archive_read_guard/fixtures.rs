//! Fixture sources and negative controls for the archive-read guard (#7585).
//!
//! These fixtures deliberately contain the unmarked and marked `metadata_json`
//! reads the guard exists to catch, so the guard module and this submodule are
//! excluded from its own tree scan. Each fixture is a miniature Rust source
//! file fed through the same [`super::scan_source`] the tree scan uses.

use super::scan_source;
use std::path::Path;

const UNMARKED_FIXTURE: &str = r#"
async fn load(conn: &deadpool_postgres::Object) {
    let row = conn
        .query_opt(
            "SELECT ei.metadata_json->>'store_date' FROM external_identities ei WHERE ei.id = $1",
            &[&1],
        )
        .await;
}
"#;

const MARKED_IN_STRING_FIXTURE: &str = r#"
async fn load(conn: &deadpool_postgres::Object) {
    let row = conn
        .query_opt(
            "-- metadata-json-archive-read: fixture documents the archive read
             SELECT ei.metadata_json->>'store_date' FROM external_identities ei WHERE ei.id = $1",
            &[&1],
        )
        .await;
}
"#;

const MARKED_ZONE_FIXTURE: &str = r#"
async fn load(conn: &deadpool_postgres::Object) {
    // metadata-json-archive-read: fixture documents the archive read above the query
    let row = conn
        .query_opt(
            "SELECT ei.metadata_json->>'store_date' FROM external_identities ei WHERE ei.id = $1",
            &[&1],
        )
        .await;
}
"#;

const EMPTY_REASON_FIXTURE: &str = r#"
async fn load(conn: &deadpool_postgres::Object) {
    // metadata-json-archive-read:
    let row = conn
        .query_opt(
            "SELECT ei.metadata_json->>'store_date' FROM external_identities ei WHERE ei.id = $1",
            &[&1],
        )
        .await;
}
"#;

const DISTANT_MARKER_FIXTURE: &str = r#"
async fn load(conn: &deadpool_postgres::Object) {
    // metadata-json-archive-read: fixture marker separated from the read by code
    let unrelated = compute();
    let row = conn
        .query_opt(
            "SELECT ei.metadata_json->>'store_date' FROM external_identities ei WHERE ei.id = $1",
            &[&1],
        )
        .await;
}
"#;

const WRITE_FIXTURE: &str = r#"
async fn seed(conn: &deadpool_postgres::Object) {
    conn.execute(
        "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json) VALUES ('comicvine', 'issue', '1', '{}'::jsonb)",
        &[],
    ).await;
    conn.execute(
        "UPDATE external_identities SET metadata_json = '{}'::jsonb WHERE id = 1",
        &[],
    ).await;
}
"#;

const TEST_MODULE_FIXTURE: &str = r#"
pub fn production() {}

#[cfg(test)]
mod tests {
    #[test]
    fn fixture_read() {
        let sql = "SELECT ei.metadata_json->>'x' FROM external_identities ei";
        assert!(sql.contains("metadata_json"));
    }
}
"#;

const NON_SQL_FIXTURE: &str = r#"
fn f() -> String {
    let s = String::from("metadata_json");
    assert!(!s.contains("metadata_json"));
    s
}
"#;

#[test]
fn fixture_with_an_unmarked_archive_read_is_flagged() {
    let hits = scan_source(UNMARKED_FIXTURE);
    assert_eq!(hits.len(), 1, "fixture read: {hits:?}");
    assert_eq!(hits[0].0, 5, "violation must point at the SQL read line");
}

#[test]
fn marker_inside_the_sql_string_satisfies_the_guard() {
    assert!(scan_source(MARKED_IN_STRING_FIXTURE).is_empty());
}

#[test]
fn marker_above_the_query_statement_satisfies_the_guard() {
    assert!(scan_source(MARKED_ZONE_FIXTURE).is_empty());
}

#[test]
fn marker_without_a_reason_does_not_satisfy_the_guard() {
    assert_eq!(scan_source(EMPTY_REASON_FIXTURE).len(), 1);
}

#[test]
fn a_marker_separated_from_the_read_by_code_does_not_reach_it() {
    assert_eq!(scan_source(DISTANT_MARKER_FIXTURE).len(), 1);
}

#[test]
fn archive_writes_are_not_reads() {
    assert!(scan_source(WRITE_FIXTURE).is_empty());
}

#[test]
fn test_module_bodies_are_out_of_scope() {
    assert!(scan_source(TEST_MODULE_FIXTURE).is_empty());
}

#[test]
fn test_files_are_out_of_scope_by_convention() {
    for name in [
        "src/foo_tests.rs",
        "src/foo/tests.rs",
        "src/tests.rs",
        "src/test_helper.rs",
        "src/foo/test_x.rs",
    ] {
        assert!(super::is_test_file(Path::new(name)), "{name}");
    }
    for name in ["src/foo.rs", "src/roll_offer.rs", "src/latest.rs"] {
        assert!(!super::is_test_file(Path::new(name)), "{name}");
    }
}

#[test]
fn non_sql_strings_mentioning_metadata_json_are_ignored() {
    assert!(scan_source(NON_SQL_FIXTURE).is_empty());
}
