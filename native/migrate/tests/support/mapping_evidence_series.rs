//! Shared #7644 fixture and helpers for `mapping_evidence_series_unresolved.rs`.

use crate::migration_files::all_migrations;
use refinery::Runner;
use serde_json::{json, Value};
use tokio_postgres::Client;

pub const MAPPING_EVIDENCE_SERIES_UNRESOLVED: i32 = 1797960483;
/// Series mappings seeded before the migration as confirmation targets; they
/// also have an empty evidence document, so the backfill copies them too.
pub const TARGET_SERIES_MAPPINGS: i64 = 24;

/// A reader, one thread, issues, one CBL source list/entry, one shared
/// definition with an entry, one external issue identity, and series mappings
/// that confirmations may name. Written before the #7644 migration runs.
pub const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (8800001, 'series-evidence-reader', 'series-evidence@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (8800001, 8800001, 'Series Evidence Thread', 'Comic', 4, 1, 'active', 4);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 8800010 + n, 8800001, n::text, 'unread', n, NOW() FROM generate_series(1, 4) AS n;
    INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
    VALUES (8800002, 8800001, 'Evidence List', 'loose', NOW(), NOW());
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (8800004, 'example/cbl', 'rev', NOW(), NOW(), NOW());
    INSERT INTO cbl_source_lists
        (id, source_id, source_path, name, declared_issue_count, content_hash, revision_sha,
         active, created_at, updated_at)
    VALUES (8800003, 8800004, 'lists/a.cbl', 'A', 1, 'hash', 'rev', TRUE, NOW(), NOW());
    INSERT INTO cbl_source_entries (id, list_id, position, series_name, issue_number, created_at)
    VALUES (8800005, 8800003, 0, 'Series', '1', NOW());
    INSERT INTO global_cbl_definitions
        (id, definition_key, name, mode, authority_user_id, created_at, updated_at)
    VALUES (8800001, 'evidence:series-unresolved', 'Evidence', 'loose', 8800001, NOW(), NOW());
    INSERT INTO global_cbl_definition_entries
        (id, definition_id, position, issue_id, is_checkpoint, checkpoint_target_issue_ids,
         gate, created_at)
    VALUES (8800007, 8800001, 0, 8800011, FALSE, '[]'::json, 'none', NOW());
    INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES (977441, 'comicvine', 'issue', '9900-1', '{}'::json, NOW(), NOW());
    INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 977500 + n, 'comicvine', 'series', '9900-' || (977500 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 24) AS n;
    INSERT INTO global_comicvine_series_mappings
        (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
         status, provenance_source, confidence, created_at, updated_at)
    SELECT 8800100 + n, 'identity:comicvine:series:9900-' || (977500 + n), 977500 + n,
           'series-edition:comicvine:' || (977500 + n), '', (977500 + n)::text,
           'confirmed', 'test', 1.0, NOW(), NOW()
    FROM generate_series(1, 24) AS n;
"#;

/// Measured series-mapping shapes from the issue inventory: mostly empty
/// documents, `repair_6517_20261217` as array/object/string, the single-row
/// source/checked_at/url/owner_repair keys, and `confirmed_series_mapping_ids`
/// arrays (order/duplicates, string id, dangling id, null, empty).
pub fn series_fixtures() -> Vec<(Value, Value)> {
    let repair_array = json!({"repair_6517_20261217": [1, "two", {"x": 1}]});
    let repair_object = json!({"repair_6517_20261217": {"before": null, "after": "4000-1"}});
    let repair_string = json!({"repair_6517_20261217": "kept"});
    let confirmed = json!({"confirmed_series_mapping_ids": [8800103, 8800101, 8800103]});
    let single_row = json!({
        "source": "repair",
        "checked_at": "2026-12-17T00:00:00Z",
        "url": "https://example.test/series",
        "owner_repair": "yes"
    });
    vec![
        (json!({}), json!({})),
        (repair_array.clone(), repair_array),
        (repair_object.clone(), repair_object),
        (repair_string.clone(), repair_string),
        (confirmed.clone(), confirmed),
        (
            json!({"confirmed_series_mapping_ids": ["8800102"]}),
            json!({"confirmed_series_mapping_ids": [8800102]}),
        ),
        (
            json!({"confirmed_series_mapping_ids": [8800101, 999999]}),
            json!({"confirmed_series_mapping_ids": [8800101, 999999]}),
        ),
        (single_row.clone(), single_row),
        (
            json!({"confirmed_series_mapping_ids": null}),
            json!({"confirmed_series_mapping_ids": null}),
        ),
        (json!({"confirmed_series_mapping_ids": []}), json!({})),
        (
            json!({"volume_id": "4050", "method": "owner_repair"}),
            json!({"volume_id": 4050, "match_method": "owner_repair"}),
        ),
    ]
}

/// The unresolved-reference shapes written by `source_adoption.rs` and
/// `participation.rs`, plus string id, null, dangling id and empty variants.
pub fn unresolved_fixtures() -> Vec<(Value, Value)> {
    let source_adoption = json!({
        "source": "cbl_source_entry",
        "cbl_source_entry_id": 8800005,
        "cbl_source_list_id": 8800003,
        "reason": "missing_external_issue_identity"
    });
    let participation = json!({
        "scope": "adopter_participation",
        "reason": "duplicate_resolved_issue",
        "definition_entry_id": 8800007,
        "definition_issue_id": 8800011,
        "external_issue_identity_id": 977441
    });
    let dangling = json!({
        "cbl_source_entry_id": 999999,
        "cbl_source_list_id": 999999,
        "definition_entry_id": 999999,
        "definition_issue_id": 999999,
        "external_issue_identity_id": 999999
    });
    vec![
        (source_adoption.clone(), source_adoption),
        (participation.clone(), participation),
        (
            json!({"cbl_source_entry_id": "8800005", "definition_entry_id": "8800007"}),
            json!({"cbl_source_entry_id": 8800005, "definition_entry_id": 8800007}),
        ),
        (
            json!({"scope": null, "cbl_source_entry_id": null, "definition_entry_id": null}),
            json!({"scope": null, "cbl_source_entry_id": null, "definition_entry_id": null}),
        ),
        (dangling.clone(), dangling),
        (json!({}), json!({})),
        (
            json!({"source": "cbl_source_entry", "scope": "adopter_participation",
                   "reason": "adopter_issue_not_found"}),
            json!({"source": "cbl_source_entry", "scope": "adopter_participation",
                   "reason": "adopter_issue_not_found"}),
        ),
    ]
}

pub async fn migrate_before(client: &mut Client) {
    let before: Vec<refinery::Migration> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < MAPPING_EVIDENCE_SERIES_UNRESOLVED)
        .collect();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}

/// Runs the pending migrations the way production does: the baseline leaves
/// `search_path` empty for the rest of the run, so every name in the
/// migration must carry its schema.
pub async fn migrate_all(client: &mut Client) -> Result<(), refinery::Error> {
    client.batch_execute("SET search_path = ''").await.unwrap();
    // Pin to the pre-drop schema: #7644's fixtures seed and read the legacy
    // evidence_json column. The #7658 drop is covered by
    // mapping_evidence_drop.rs.
    let all: Vec<_> = all_migrations()
        .into_iter()
        .filter(|migration| migration.version() < 1798344370)
        .collect();
    let mut runner = Runner::new(&all);
    runner.set_migration_table_name("public.refinery_schema_history");
    let result = runner.run_async(client).await.map(|_| ());
    client.batch_execute("RESET ALL").await.unwrap();
    result
}

pub async fn insert_series(client: &Client, index: i32, evidence: &Value) {
    let identity_id = 977600 + index;
    let mapping_id = 8800200 + index;
    client
        .execute(
            "INSERT INTO external_identities
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1, 'comicvine', 'series', '9901-' || ($1::int)::text,
                     '{}'::json, NOW(), NOW())",
            &[&identity_id],
        )
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO global_comicvine_series_mappings
                 (id, identity_key, external_identity_id, edition_key, publisher_key,
                  volume_key, status, provenance_source, confidence, evidence_json,
                  created_at, updated_at)
             VALUES ($1, 'identity:comicvine:series:9901-' || ($2::int)::text, $2,
                     'series-edition:comicvine:9901-' || ($2::int)::text, '',
                     ($2::int)::text, 'confirmed', 'test', 1.0, $3::text::jsonb, NOW(), NOW())",
            &[&mapping_id, &identity_id, &evidence.to_string()],
        )
        .await
        .unwrap();
}

pub async fn insert_unresolved(client: &Client, index: i32, evidence: &Value) {
    client
        .execute(
            "INSERT INTO global_cbl_definition_unresolved_references
                 (id, definition_id, custom_cbl_list_id, \"position\",
                  external_issue_identity_id, external_series_identity_id,
                  series_name, issue_number, evidence_json, created_at)
             VALUES ($1, 8800001, NULL, $2, NULL, NULL, 'Series', ($2::int)::text,
                     $3::text::jsonb, NOW())",
            &[&(8800300 + index), &index, &evidence.to_string()],
        )
        .await
        .unwrap();
}

pub async fn rebuilt_series(client: &Client, mapping_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT mapping_evidence_as_json(e.id)::text FROM mapping_evidence e
             WHERE e.global_series_mapping_id = $1",
            &[&mapping_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

pub async fn rebuilt_unresolved(client: &Client, reference_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT mapping_evidence_as_json(e.id)::text FROM mapping_evidence e
             WHERE e.unresolved_reference_id = $1",
            &[&reference_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

pub async fn series_counts(client: &Client) -> (i64, i64, i64) {
    let row = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE global_series_mapping_id IS NOT NULL),
                    (SELECT count(*) FROM mapping_evidence_series_confirmations),
                    (SELECT count(*) FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.global_series_mapping_id IS NOT NULL
                       AND r.repair_tag = 'unparsed')",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1), row.get(2))
}

pub async fn unresolved_counts(client: &Client) -> (i64, i64) {
    let row = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE unresolved_reference_id IS NOT NULL),
                    (SELECT count(*) FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.unresolved_reference_id IS NOT NULL
                       AND r.repair_tag = 'unparsed')",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}
