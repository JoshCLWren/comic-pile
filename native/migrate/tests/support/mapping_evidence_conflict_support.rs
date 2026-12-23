//! #7643 fixtures and helpers for `mapping_evidence_conflicts.rs`: the seed rows the
//! backfill copies, one conflict per measured evidence shape with the
//! document the read path must rebuild for it, and the shared DB helpers.

use serde_json::{json, Value};
use tokio_postgres::Client;

/// A reader, thread, issues, identities, personal mappings and global winners.
pub const SEED: &str = r#"
    INSERT INTO users (id, username, email, password_hash, created_at)
    VALUES (76430, 'conflict-reader', 'conflict@example.test', 'x', NOW());
    INSERT INTO threads (id, user_id, title, format, issues_remaining, queue_position, status, total_issues)
    VALUES (76430, 76430, 'Conflict Thread', 'Comic', 3, 1, 'active', 3);
    INSERT INTO issues (id, thread_id, issue_number, status, position, created_at)
    SELECT 76430 + n, 76430, n::text, 'unread', n, NOW() FROM generate_series(1, 3) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES (976431, 'comicvine', 'issue', '5000-1', '{}'::json, NOW(), NOW()),
           (976432, 'comicvine', 'issue', '5000-2', '{}'::json, NOW(), NOW()),
           (976433, 'comicvine', 'series', '5000-series-1', '{}'::json, NOW(), NOW()),
           (976434, 'comicvine', 'series', '5000-series-2', '{}'::json, NOW(), NOW());
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976440 + n, 'comicvine', 'issue', '5000-pool-' || (976440 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    SELECT 976450 + n, 'comicvine', 'series', '5000-series-pool-' || (976450 + n), '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO issue_external_identity_mappings
        (id, issue_id, external_identity_id, status, evidence_json, created_at, updated_at)
    SELECT 86430 + n, 76430 + ((n - 1) % 3) + 1, 976440 + n, 'confirmed', '{}'::json, NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO thread_external_series_mappings
        (id, thread_id, external_identity_id, status, created_at, updated_at)
    SELECT 76460 + n, 76430, 976450 + n, 'confirmed', NOW(), NOW()
    FROM generate_series(1, 10) AS n;
    INSERT INTO global_comicvine_issue_mappings
        (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
         issue_number_key, status, provenance_source, evidence_json, created_at, updated_at)
    VALUES (96431, 'identity:comicvine:issue:5000-1', 976431,
            'issue-edition:comicvine:5000-1', '', '5000', '1', 'confirmed', 'test',
            '{}'::jsonb, NOW(), NOW());
    INSERT INTO global_comicvine_series_mappings
        (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
         status, provenance_source, confidence, evidence_json, created_at, updated_at)
    VALUES (96432, 'identity:comicvine:series:5000-series-1', 976433,
            'series-edition:comicvine:5000-series-1', '', '5000', 'confirmed', 'test',
            1.0, '{}'::jsonb, NOW(), NOW());
"#;

/// Each fixture row: mapping kind, stored JSON, expected rebuilt JSON.
pub fn fixtures() -> Vec<(&'static str, Value, Value)> {
    let facts = |edition: &str, personal: Value, external: &str| {
        json!({
            "edition_key": edition,
            "personal_mapping_id": personal,
            "user_id": 76430,
            "external_id": external,
            "status": "confirmed"
        })
    };
    let full = json!({
        "edition_key": "issue-edition:comicvine:4050-1", "personal_mapping_id": 86431,
        "user_id": 76430, "external_id": "5000-2", "status": "confirmed",
        "thread_id": 76430, "source": "comicvine", "volume_id": 4050,
        "issue_label": "#1", "match_method": "volume_issue_number",
        "rich_metadata_ingested": true, "source_path": "lists/a.cbl",
        "source_position": 3, "comicvine_volume_id": 4050,
        "comicvine_issue_id": 97601, "repository": "DieselTech/CBL",
        "position": 7, "revision_sha": "abc123", "content_hash": "f00d"
    });
    let mut normalized_stored = facts("e2", json!("86432"), "5000-2");
    normalized_stored["user_id"] = json!("76430");
    normalized_stored["status"] = json!("candidate");
    normalized_stored["volume_id"] = json!("4050");
    normalized_stored["method"] = json!("title_year");
    let mut normalized_expected = normalized_stored.clone();
    normalized_expected["personal_mapping_id"] = json!(86432);
    normalized_expected["user_id"] = json!(76430);
    normalized_expected["volume_id"] = json!(4050);
    let _ = normalized_expected
        .as_object_mut()
        .unwrap()
        .remove("method");
    normalized_expected["match_method"] = json!("title_year");
    let series = json!({
        "edition_key": "series-edition:comicvine:old",
        "personal_mapping_id": 76461,
        "user_id": 76430,
        "external_id": "5000-series-2",
        "status": "confirmed"
    });
    let nulls = json!({
        "user_id": null,
        "personal_mapping_id": null,
        "status": null,
        "external_id": null,
        "edition_key": null,
        "prior_pointer": null
    });
    let mut notes = facts("e5", json!(86433), "5000-2");
    notes["repair"] = json!("moved after #6517 review");
    notes["repair_6517_20261217"] = json!({"before": null, "after": "4000-1"});
    notes["method"] = json!("legacy");
    notes["match_method"] = json!("volume_issue_number");
    let dangling = json!({
        "thread_id": 999999,
        "user_id": 999999,
        "personal_mapping_id": 999999,
        "status": "confirmed",
        "external_id": "5000-2",
        "edition_key": "e7"
    });
    let mut text_numbers = facts("x", json!(86432), "unused");
    text_numbers["edition_key"] = json!(123);
    text_numbers["external_id"] = json!(50002);
    let mut text_numbers_expected = text_numbers.clone();
    text_numbers_expected["edition_key"] = json!("123");
    text_numbers_expected["external_id"] = json!("50002");
    vec![
        ("issue", full.clone(), full),
        ("issue", normalized_stored, normalized_expected),
        ("series", series.clone(), series),
        ("issue", nulls.clone(), nulls),
        ("issue", notes.clone(), notes),
        ("series", json!({}), json!({})),
        ("issue", dangling.clone(), dangling),
        ("issue", text_numbers, text_numbers_expected),
    ]
}

/// Inserts one conflict row with its evidence document.
pub async fn insert_conflict(
    client: &Client,
    id: i32,
    kind: &str,
    edition_key: &str,
    evidence: &Value,
) {
    let (series_id, issue_id, competing_id) = if kind == "series" {
        (Some(96432_i32), None, 976434_i32)
    } else {
        (None, Some(96431_i32), 976432_i32)
    };
    let competing_key = format!("identity:comicvine:{kind}:fixture-{id}");
    client
        .execute(
            "INSERT INTO global_comicvine_mapping_conflicts
                 (id, mapping_kind, edition_key, winning_series_mapping_id,
                  winning_issue_mapping_id, competing_identity_key,
                  competing_external_identity_id, reason, evidence_json, resolved_at, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'test', $8::text::jsonb, NULL, NOW())",
            &[
                &id,
                &kind,
                &edition_key,
                &series_id,
                &issue_id,
                &competing_key,
                &competing_id,
                &evidence.to_string(),
            ],
        )
        .await
        .unwrap();
}

/// The document the read path rebuilds for one conflict.
pub async fn rebuilt(client: &Client, conflict_id: i32) -> Value {
    let text: String = client
        .query_one(
            "SELECT public.global_comicvine_mapping_conflict_evidence_json($1)::text",
            &[&conflict_id],
        )
        .await
        .unwrap()
        .get(0);
    serde_json::from_str(&text).unwrap()
}

/// (conflict evidence rows, their `unparsed` repair rows).
pub async fn conflict_evidence_counts(client: &Client) -> (i64, i64) {
    let row = client
        .query_one(
            "SELECT (SELECT count(*) FROM mapping_evidence WHERE mapping_conflict_id IS NOT NULL),
                    (SELECT count(*) FROM mapping_evidence_repairs r
                     JOIN mapping_evidence e ON e.id = r.evidence_id
                     WHERE e.mapping_conflict_id IS NOT NULL
                       AND r.repair_tag = 'unparsed')",
            &[],
        )
        .await
        .unwrap();
    (row.get(0), row.get(1))
}
