//! #7887: index-path guard for the Roll snapshot reader.
//!
//! The guard explains the real owner-scoped snapshot statement, built from
//! `snapshot_ctes()` and `snapshot_projection()`, with sequential scans off.
//! A Seq Scan on a guarded reader table means no index serves that read.

use crate::db;
use crate::test_support::{self, index_path::assert_index_path};

/// The #7590 reader tables that the snapshot statement reads. `events` and
/// `snapshots` are in the #7590 list but the snapshot statement reads neither.
const GUARDED: &[&str] = &[
    "issues",
    "threads",
    "external_identities",
    "issue_external_identity_mappings",
    "custom_cbl_entries",
    "custom_cbl_lists",
    "custom_cbl_overlap_decisions",
    "thread_external_series_mappings",
    "dependencies",
    "collection_exclusions",
    "tag_assignments",
    "tags",
    "roll_tag_filters",
    "catalog_issues",
    "catalog_series",
    "global_cbl_definitions",
    "global_cbl_definition_adoptions",
];

fn snapshot_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{},\n{}\nSELECT value::text FROM snapshot",
        super::snapshot_ctes(),
        super::snapshot_projection()
    )
}

fn compact_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{}\nSELECT value::text FROM snapshot",
        crate::option_inputs::compact::compact_snapshot_ctes()
    )
}

#[tokio::test]
async fn snapshot_reader_has_an_index_path_for_every_guarded_table() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let mut conn = db::checkout(&state).await.expect("guard connection");
    let owner = 9881i32;
    assert_index_path(&mut conn, &snapshot_statement(), &[&owner], GUARDED)
        .await
        .expect("owner-scoped snapshot reader");
    // #7944: the rating path now uses the compact snapshot. It reads the same
    // owner-scoped tables except the two global CBL definition relations, and
    // needs the same indexed dependency predicate.
    let compact_guarded: Vec<&str> = GUARDED
        .iter()
        .copied()
        .filter(|table| {
            *table != "global_cbl_definitions" && *table != "global_cbl_definition_adoptions"
        })
        .collect();
    assert_index_path(&mut conn, &compact_statement(), &[&owner], &compact_guarded)
        .await
        .expect("owner-scoped compact snapshot reader");
    // The pre-#7887 dependency predicate fails the same guard.
    let error = assert_index_path(&mut conn, &pre_change_statement(), &[&owner], GUARDED)
        .await
        .unwrap_err();
    assert!(error.contains("Seq Scan on dependencies"), "{error}");
}

/// The pre-#7887 owner predicate of `enforced_prerequisites`.
const OLD_OWNER_PREDICATE: &str = "      AND (EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.source_issue_id)
        OR EXISTS (SELECT 1 FROM owned_issues i WHERE i.id = d.target_issue_id))
    LIMIT";

/// The same statement with the pre-#7887 predicate put back in place.
fn pre_change_statement() -> String {
    let current = snapshot_statement();
    let start = current
        .find("      -- #7887: one indexed lookup per edge end.")
        .expect("current owner predicate");
    let end = start + current[start..].find("    LIMIT").expect("probe limit") + "    LIMIT".len();
    format!("{}{}{}", &current[..start], OLD_OWNER_PREDICATE, &current[end..])
}

#[tokio::test]
async fn enforced_prerequisites_match_the_pre_change_predicate() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("parity connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (9881, 'index-path-owner', NOW()), (9882, 'index-path-other', NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (9891, 9881, 'Owned', 2, 1, 'active', NOW()),
               (9892, 9882, 'Other', 2, 1, 'active', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (98911, 9891, '1', 'read', NOW(), 1),
               (98912, 9891, '2', 'unread', NOW(), 2),
               (98921, 9892, '1', 'read', NOW(), 1),
               (98922, 9892, '2', 'unread', NOW(), 2);
        INSERT INTO dependencies
            (id, created_at, source_issue_id, target_issue_id, note, origin, classification, provenance)
        VALUES
            -- owned to owned, reader origin
            (98801, NOW(), 98911, 98912, NULL, 'reader', NULL, NULL),
            -- owned source only, unknown historical origin
            (98802, NOW(), 98911, 98922, NULL, NULL, NULL, NULL),
            -- owned target only, free-text note
            (98803, NOW(), 98921, 98912, 'read this first', NULL, NULL, NULL),
            -- neither end owned
            (98804, NOW(), 98921, 98922, NULL, 'reader', NULL, NULL),
            -- owned, but inert legacy notes and converted rows
            (98805, NOW(), 98912, 98911, 'cbl-order:7', NULL, NULL, NULL),
            (98806, NOW(), 98922, 98911, 'canonical:rule:2', NULL, NULL, NULL),
            (98807, NOW(), 98921, 98911, NULL, 'converted', 'A', 'cbl');
        "#,
    )
    .await
    .expect("seed dependency shapes");
    let mut snapshots = Vec::new();
    for sql in [pre_change_statement(), snapshot_statement()] {
        let raw: String = conn
            .query_one(sql.as_str(), &[&9881i32])
            .await
            .expect("snapshot")
            .get(0);
        let value: serde_json::Value = serde_json::from_str(&raw).expect("snapshot json");
        snapshots.push(value["prerequisites"].clone());
    }
    assert_eq!(snapshots[1], snapshots[0]);
    let ids: Vec<i64> = snapshots[1]
        .as_array()
        .expect("prerequisites array")
        .iter()
        .map(|row| row["id"].as_i64().expect("id"))
        .collect();
    assert_eq!(ids, vec![98801, 98802, 98803]);
}
