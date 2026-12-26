//! DB-backed catch-up regressions: a failed fetch leaves the row rotatable and
//! the next run fills it, while a filled row is never a candidate again.

use super::*;
use crate::outbound::RecordingFakeOutbound;
use bytes::Bytes;
use http::{HeaderMap, StatusCode};
use serde_json::{json, Value};

fn fake(state: &AppState) -> &RecordingFakeOutbound {
    state.recording_fake().expect("recording provider")
}

/// Every field `FIELDS` requests: `normalized_metadata` rejects a short answer.
fn provider_payload(issue_id: u32) -> Value {
    json!({
        "status_code": 1,
        "results": {
            "id": issue_id,
            "name": "Catch Up",
            "issue_number": "1",
            "cover_date": "1988-03-01",
            "store_date": "1988-03-24",
            "image": {"medium_url": "https://img.example/medium.jpg"},
            "volume": {"id": 4001, "name": "Hellblazer"},
            "person_credits": [{"id": 1, "name": "Writer", "role": "writer"}],
            "character_credits": [],
            "team_credits": [],
            "story_arc_credits": [],
            "date_last_updated": "2026-11-01 17:33:53"
        }
    })
}

fn push_payload(state: &AppState, issue_id: u32) {
    fake(state).push_ok(
        StatusCode::OK,
        HeaderMap::new(),
        Bytes::from(provider_payload(issue_id).to_string()),
    );
}

/// One owned issue confirmed to ComicVine issue 501, with an empty metadata
/// archive (no deep fetch yet).
async fn seed_roster_only_issue(state: &AppState) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(
        "INSERT INTO users (id, username, is_admin, created_at) \
         VALUES (1, 'catchup-owner', false, now()); \
         INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id) \
         VALUES (1, 'Owned', 1, 1, 'active', 1); \
         INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) \
         VALUES (1, 1, '1', 'unread', 1, now()); \
         INSERT INTO external_identities \
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES (1, 'comicvine', 'issue', '501', '{}'::json, now(), now()); \
         INSERT INTO issue_external_identity_mappings \
           (issue_id, external_identity_id, status, confidence, created_at, updated_at, evidence_json) \
         VALUES (1, 1, 'confirmed', 1.0, now(), now(), '{}'::json);",
    )
    .await
    .expect("seed owned roster-only issue");
}

async fn stored_metadata(conn: &deadpool_postgres::Object) -> Value {
    let text: String = conn
        .query_one(
            "SELECT metadata_json::text FROM external_identities WHERE id = 1",
            &[],
        )
        .await
        .expect("read stored metadata")
        .get(0);
    serde_json::from_str(&text).expect("stored metadata is JSON")
}

#[tokio::test]
async fn one_pass_fills_a_missing_detail_row_and_never_reselects_it() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    seed_roster_only_issue(&state).await;
    let conn = db::checkout(&state).await.expect("assert connection");

    // No credential: no candidate is read and no provider call is made.
    let unconfigured = run(&state, None, None).await.expect("unconfigured pass");
    assert_eq!(unconfigured.checked, 0);
    assert!(fake(&state).calls().is_empty());

    push_payload(&state, 501);
    let report = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("catch-up pass");
    assert_eq!(
        report,
        CatchupReport {
            checked: 1,
            filled: 1,
            failed: 0,
            skipped: 0,
            rate_limited: false
        }
    );
    let stored = stored_metadata(&conn).await;
    assert_eq!(stored["creator_credits"][0]["name"], "Writer");
    assert_eq!(stored["raw_provider_payload"]["id"], json!(501));
    assert!(stored["deep_metadata_refreshed_at"].is_string());
    assert_eq!(fake(&state).calls().len(), 1);

    // A complete row is no longer a candidate: no second provider call.
    let second = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("second pass");
    assert_eq!(second.checked, 0);
    assert_eq!(fake(&state).calls().len(), 1);
}

#[tokio::test]
async fn an_append_hydrates_each_new_issue_once() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    seed_roster_only_issue(&state).await;
    let conn = db::checkout(&state).await.expect("assert connection");

    push_payload(&state, 501);
    let report =
        hydrate_adopted(&state, 1, &[(1_i32, "501".to_string())], "TESTKEY123", None).await;
    assert_eq!(
        report,
        CatchupReport {
            checked: 1,
            filled: 1,
            failed: 0,
            skipped: 0,
            rate_limited: false
        }
    );
    assert_eq!(fake(&state).calls().len(), 1);
    let stored = stored_metadata(&conn).await;
    assert_eq!(stored["creator_credits"][0]["name"], "Writer");
}

#[tokio::test]
async fn a_throttled_fetch_leaves_the_row_for_the_next_run_to_fill() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    seed_roster_only_issue(&state).await;
    let conn = db::checkout(&state).await.expect("assert connection");

    fake(&state).push_ok(
        StatusCode::TOO_MANY_REQUESTS,
        HeaderMap::new(),
        Bytes::new(),
    );
    let first = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("throttled pass");
    assert_eq!(first.checked, 1);
    assert_eq!(first.filled, 0);
    assert!(first.rate_limited);
    assert!(
        stored_metadata(&conn)
            .await
            .get("deep_metadata_refreshed_at")
            .is_none(),
        "nothing is stored on a throttle"
    );

    push_payload(&state, 501);
    let second = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("retry pass");
    assert_eq!(second.filled, 1);
    assert!(!second.rate_limited);
    let stored = stored_metadata(&conn).await;
    assert!(
        stored["deep_metadata_refreshed_at"].is_string(),
        "the retry fills the row"
    );
}

#[tokio::test]
async fn shared_identity_uses_one_batch_slot_without_starving_the_next_identity() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    seed_roster_only_issue(&state).await;
    let conn = db::checkout(&state).await.expect("assert connection");
    conn.batch_execute(
        "UPDATE external_identities SET updated_at = now() - interval '1 day' WHERE id = 1; \
         INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) \
         VALUES (2, 1, '2', 'unread', 2, now()), (3, 1, '3', 'unread', 3, now()); \
         INSERT INTO external_identities \
           (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES (2, 'comicvine', 'issue', '502', '{}'::json, now(), now()); \
         INSERT INTO issue_external_identity_mappings \
           (issue_id, external_identity_id, status, confidence, created_at, updated_at, evidence_json) \
         VALUES (2, 1, 'confirmed', 1.0, now(), now(), '{}'::json), \
                (3, 2, 'confirmed', 1.0, now(), now(), '{}'::json);",
    )
    .await
    .expect("seed a shared identity and the next distinct identity");
    let rows = conn
        .query(CANDIDATE_SQL, &[&2_i64])
        .await
        .expect("select one bounded candidate per identity");
    let candidates: Vec<(i32, i32)> = rows.iter().map(|row| (row.get(1), row.get(2))).collect();
    assert_eq!(candidates, vec![(1, 1), (3, 2)]);
}

/// #8012: a save refused by the shared-reader graph guard is recorded as a
/// skip, not a failure, and the nightly catch-up must not refetch the
/// identity on the following pass. The refusal is a correct, final verdict
/// for as long as the guarding condition holds.
#[tokio::test]
async fn a_guard_refused_save_is_skipped_not_retried_every_night() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("assert connection");

    // User 2 owns issue 1 confirmed to comicvine external_id "2021".
    // User 1 shares the same identity and has a reading-constraint cycle that
    // is only contained by the exclusion on the stored 9001 volume: any patch
    // that moves the identity to another volume is refused by the shared
    // graph guard, for as long as the cycle stands.
    conn.batch_execute(
        "INSERT INTO users (id, username, is_admin, created_at) \
         VALUES (1, 'cyclic-reader', false, now()),(2, 'catchup-owner', false, now()); \
         INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at) \
            VALUES (11, 1, 'Cyclic reader A', 1, 1, 'active', NOW()), \
                   (12, 1, 'Cyclic reader B', 1, 2, 'active', NOW()), \
                   (21, 2, 'Owned', 1, 1, 'active', NOW()); \
         INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
            VALUES (101, 11, '1', 1, 'unread', NOW()), \
                   (102, 12, '1', 1, 'unread', NOW()), \
                   (1, 21, '1', 1, 'unread', NOW()); \
         INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
            VALUES (111, 'comicvine', 'issue', '2021', '{\"volume\":{\"id\":9001}}'::json, NOW(), NOW()); \
         INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, created_at, updated_at, evidence_json) \
            VALUES (101, 111, 'confirmed', 1.0, NOW(), NOW(), '{}'::json), \
                   (102, 111, 'confirmed', 1.0, NOW(), NOW(), '{}'::json), \
                   (1, 111, 'confirmed', 1.0, NOW(), NOW(), '{}'::json); \
         INSERT INTO collection_exclusions (user_id, provider, external_volume_id, created_at) \
            VALUES (1, 'comicvine', '9001', NOW()); \
         INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at) \
            VALUES (13, 1, 'Private reader order', 'strict', NOW(), NOW()); \
         INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at) \
            VALUES (13, 101, 0, NOW()), (13, 102, 1, NOW()); \
         INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
            VALUES (102, 101, 'reader', NOW());",
    )
    .await
    .expect("seed shared identity with a cyclic reader");

    // First nightly pass: the provider answers with a fresh payload (volume
    // moved off the excluded 9001), the graph guard refuses the save.
    push_payload(&state, 2021);
    let first = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("first pass");
    assert_eq!(first.checked, 1);
    assert_eq!(first.filled, 0);
    assert_eq!(first.failed, 0, "a guard refusal is not a failure");
    assert_eq!(first.skipped, 1, "a guard refusal is recorded as a skip");
    assert_eq!(fake(&state).calls().len(), 1);

    // The refused save rolled back: the stored metadata is untouched.
    let volume: String = conn
        .query_one(
            "SELECT metadata_json #>> '{volume,id}' FROM external_identities WHERE id = 111",
            &[],
        )
        .await
        .expect("read identity")
        .get(0);
    assert_eq!(volume, "9001", "the refused write must roll back");

    // The next nightly pass must not refetch the refused identity at all:
    // the deferral moves the rotation cursor out of the candidate window.
    let second = run(&state, Some("TESTKEY123"), None)
        .await
        .expect("second pass");
    assert_eq!(second.checked, 0);
    assert_eq!(second.skipped, 0);
    assert_eq!(
        fake(&state).calls().len(),
        1,
        "a refused identity must not be refetched nightly"
    );
}
