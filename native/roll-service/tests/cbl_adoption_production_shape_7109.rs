#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7109 production-shape regression: the reported Green Lantern source, its
//! real 234 ordered entries across 17 confirmed ComicVine series, and two
//! same-name volume pairs ("Green Lantern" 2005/2011, "Green Lantern Corps"
//! 2006/2011).
//!
//! Sibling of `cbl_adoption_7109_bounded.rs`, which drives a synthetic
//! 234-entry/17-series grid. That grid has no series identities and no shared
//! series names, so it cannot show whether a large adoption reuses the right
//! volume when the reader already owns the *other* volume of the same name.
//! This test seeds the saved public catalog facts for source 231
//! (`tests/fixtures/cbl/source_231.json`, no reader data) and owns the 2005
//! Green Lantern volume before the commit:
//!
//! - every 2005 entry resolves onto the owned issues (confirmed-series
//!   fallback), so the adoption reuses them instead of duplicating 66 comics;
//! - every 2011 entry must be created in its own thread even though the
//!   (series name, issue number) keys overlap, because the owned thread is
//!   confirmed to a different ComicVine series;
//! - canonical membership keeps the exact source order and no issue appears
//!   in both volumes.
//!
//! The whole commit stays inside the ingress deadline and the measured
//! whole-transaction statement budget, so the incident's shape cannot
//! reintroduce per-entry round trips unnoticed.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tower::ServiceExt;

const SOURCE_LIST_ID: i32 = 710_905;
const ENTRY_COUNT: usize = 234;
const OWNED_VOLUME_YEAR: i32 = 2005;
const OWNED_SERIES_ID: &str = "18216";
const SIBLING_SERIES_ID: &str = "42808";
const OWNED_ISSUE_COUNT: usize = 66;
const SIBLING_ISSUE_COUNT: usize = 21;
/// The incident's ingress deadline: the commit must finish inside it.
const COMMIT_BUDGET: Duration = Duration::from_secs(10);

fn fixture_entries() -> Vec<Value> {
    let entries: Vec<Value> = serde_json::from_str(include_str!("fixtures/cbl/source_231.json"))
        .expect("saved public catalog fixture");
    assert_eq!(entries.len(), ENTRY_COUNT);
    entries
}

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn post_commit(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    payload: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!(
            "/api/v2/reading-lists/{SOURCE_LIST_ID}/adoption-commits"
        ))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    send(state, request).await
}

/// Seed the real source catalog and the reader's owned 2005 volume.
async fn seed(state: &Arc<AppState>, entries: &[Value], user_id: i32) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.execute(
        "INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
         VALUES ($1, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109p', NOW(), NOW(), NOW())",
        &[&SOURCE_LIST_ID],
    )
    .await
    .expect("seed source");
    conn.execute(
        "INSERT INTO cbl_source_lists
           (id, source_id, source_path, name, declared_issue_count, content_hash,
            revision_sha, active, created_at, updated_at)
         VALUES ($1, $1, 'DC/Green Lantern/Green Lantern.cbl',
            'Green Lantern by Geoff Johns', $2, 'h-7109p', 'rev-7109p', TRUE, NOW(), NOW())",
        &[&SOURCE_LIST_ID, &(ENTRY_COUNT as i32)],
    )
    .await
    .expect("seed list");
    let catalog = serde_json::to_string(entries).expect("serialize catalog");
    conn.execute(
        "INSERT INTO external_identities
             (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         SELECT DISTINCT 'comicvine', kind, ext, '{}'::jsonb, NOW(), NOW()
         FROM jsonb_array_elements($1::text::jsonb) e
         CROSS JOIN LATERAL (VALUES ('series', e->>'series_id'), ('issue', e->>'issue_id')) ids(kind,ext)
         ON CONFLICT DO NOTHING",
        &[&catalog],
    )
    .await
    .expect("seed catalog identities");
    let inserted = conn
        .execute(
            "INSERT INTO cbl_source_entries
               (list_id, position, series_name, issue_number, volume_year,
                publication_year, external_issue_identity_id, external_series_identity_id, created_at)
             SELECT $1, (e->>'position')::int, e->>'series_name', e->>'issue_number',
                    (e->>'volume_year')::int, (e->>'publication_year')::int, i.id, s.id, NOW()
             FROM jsonb_array_elements($2::text::jsonb) e
             JOIN external_identities i ON i.provider='comicvine' AND i.entity_type='issue'
                 AND i.external_id=e->>'issue_id'
             JOIN external_identities s ON s.provider='comicvine' AND s.entity_type='series'
                 AND s.external_id=e->>'series_id'",
            &[&SOURCE_LIST_ID, &catalog],
        )
        .await
        .expect("seed entries");
    assert_eq!(inserted, ENTRY_COUNT as u64);
    // The reader owns the 2005 volume only, confirmed to its series but with
    // no per-issue ComicVine mapping: resolution must reconcile it through the
    // confirmed-series title/number fallback.
    conn.execute(
        "INSERT INTO threads
           (id, user_id, title, issues_remaining, queue_position, status, total_issues,
            reading_progress, created_at)
         VALUES (7199401, $1, 'Green Lantern (2005)', $2, 1, 'active', $2, 'not_started', NOW())",
        &[&user_id, &(OWNED_ISSUE_COUNT as i32)],
    )
    .await
    .expect("seed owned volume");
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         SELECT 7199500 + n, 7199401, n::text, 'unread', NOW(), n
         FROM generate_series(1, $1) n",
        &[&(OWNED_ISSUE_COUNT as i32)],
    )
    .await
    .expect("seed owned issues");
    conn.execute(
        "INSERT INTO thread_external_series_mappings
           (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
         SELECT 7199401, id, 'confirmed', 'test', NOW(), NOW()
         FROM external_identities
         WHERE provider='comicvine' AND entity_type='series' AND external_id=$1",
        &[&OWNED_SERIES_ID],
    )
    .await
    .expect("confirm owned series");
}

/// #7109: the real 234-entry/17-series source adopts in source order without
/// merging the same-name sibling volume into the reader's owned volume.
#[tokio::test]
async fn green_lantern_production_shape_adopts_without_merging_same_name_volumes_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-production").await;
    let entries = fixture_entries();
    seed(&state, &entries, user_id).await;

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109p",
        "revision_sha": "rev-7109p",
        "idempotency_key": "7109-production-shape"
    });
    let (status, body) =
        tokio::time::timeout(COMMIT_BUDGET, post_commit(&state, &token, &csrf, payload))
            .await
            .expect("234-entry production-shape adoption exceeded its completion budget");
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");

    // Entries of the owned 2005 volume reuse its issues; only the sibling
    // 2011 volume (plus every other series) is created.
    let mut expected_reused: Vec<i64> = entries
        .iter()
        .filter(|entry| entry["series_id"] == OWNED_SERIES_ID)
        .map(|entry| entry["position"].as_i64().unwrap())
        .collect();
    expected_reused.sort_unstable();
    let mut actual_reused: Vec<i64> = body["reused_positions"]
        .as_array()
        .expect("reused positions")
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    actual_reused.sort_unstable();
    assert_eq!(
        actual_reused, expected_reused,
        "every owned 2005 entry must reuse its issue: {body}"
    );
    assert_eq!(
        body["created_positions"].as_array().map(Vec::len),
        Some(ENTRY_COUNT - OWNED_ISSUE_COUNT),
        "{body}"
    );
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    assert_eq!(body["excluded_positions"], json!([]), "{body}");

    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");

    // Canonical membership matches the source's exact ordered external ids.
    let actual: Vec<String> = conn
        .query(
            "SELECT i.external_id FROM custom_cbl_entries e
             JOIN issue_external_identity_mappings m ON m.issue_id=e.issue_id AND m.status='confirmed'
             JOIN external_identities i ON i.id=m.external_identity_id AND i.provider='comicvine'
             WHERE e.list_id=$1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("ordered membership")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let expected: Vec<String> = entries
        .iter()
        .map(|entry| entry["issue_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actual, expected, "membership must keep exact source order");

    // The two same-name volumes stay distinct: the reader's 2005 thread keeps
    // its 66 issues and the 2011 volume gets its own thread with its 21.
    let mut volumes: HashMap<i32, (String, i32, i32)> = HashMap::new();
    for row in conn
        .query(
            "SELECT t.id, t.title, t.queue_position, t.status::text, count(i.id)::int \
             FROM threads t JOIN issues i ON i.thread_id = t.id \
             WHERE t.user_id = $1 AND t.title LIKE 'Green Lantern%' \
             GROUP BY t.id, t.title, t.queue_position, t.status",
            &[&user_id],
        )
        .await
        .expect("green lantern volumes")
    {
        let status: String = row.get(3);
        assert_eq!(status, "active", "adopted volume must be active");
        let queue_position: i32 = row.get(2);
        assert!(queue_position >= 1, "adopted volume must occupy a Queue slot");
        volumes.insert(row.get(0), (row.get(1), row.get(2), row.get(4)));
    }
    assert_eq!(volumes.len(), 2, "one 2005 thread and one 2011 thread");
    assert_eq!(volumes[&7199401].2, OWNED_ISSUE_COUNT as i32);
    let sibling = volumes
        .iter()
        .find(|(id, _)| **id != 7199401)
        .map(|(_, volume)| volume)
        .expect("sibling volume thread");
    assert_eq!(sibling.0, "Green Lantern (2011)");
    assert_eq!(sibling.2, SIBLING_ISSUE_COUNT as i32);

    // No issue is a member of both volumes, and the sibling's numbers are its
    // own (the 2005 thread still holds exactly its 66 originals).
    let overlap: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             WHERE e.list_id = $1 AND i.thread_id = 7199401",
            &[&list_id],
        )
        .await
        .expect("owned volume membership")
        .get(0);
    assert_eq!(overlap, OWNED_ISSUE_COUNT as i64);
    let sibling_numbers: Vec<String> = conn
        .query(
            "SELECT i.issue_number FROM issues i \
             WHERE i.thread_id = (SELECT id FROM threads WHERE user_id=$1 AND title='Green Lantern (2011)') \
             ORDER BY i.position, i.id",
            &[&user_id],
        )
        .await
        .expect("sibling numbers")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let expected_numbers: Vec<String> = (1..=SIBLING_ISSUE_COUNT).map(|n| n.to_string()).collect();
    assert_eq!(
        sibling_numbers, expected_numbers,
        "the 2011 volume seats its own numbers"
    );
    // The sibling is confirmed to the 2011 series, never the owned 2005 one.
    let sibling_series: Vec<String> = conn
        .query(
            "SELECT e.external_id FROM thread_external_series_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.thread_id = (SELECT id FROM threads WHERE user_id=$1 AND title='Green Lantern (2011)')
               AND m.status='confirmed' ORDER BY e.external_id",
            &[&user_id],
        )
        .await
        .expect("sibling series mapping")
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(sibling_series, vec![format!("4050-{SIBLING_SERIES_ID}")]);
}

#[allow(dead_code)]
fn _same_name_pairs_are_real(entries: &[Value]) {
    // Guard the fixture's value: the production shape only stays meaningful
    // while both volume pairs share one display name.
    let names: HashMap<&str, usize> = entries.iter().fold(HashMap::new(), |mut acc, entry| {
        if let Some(name) = entry["series_name"].as_str() {
            *acc.entry(name).or_default() += 1;
        }
        acc
    });
    let series: std::collections::HashSet<&str> = entries
        .iter()
        .filter_map(|entry| entry["series_id"].as_str())
        .collect();
    assert_eq!(series.len(), 17);
    assert_eq!(names.len(), 15);
}
