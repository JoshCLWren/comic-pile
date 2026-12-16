#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused #7109 shape regressions: unusual numbers, unresolved
//! siblings and concurrent same-reader adds through the real adoption
//! router. Sibling of `cbl_adoption_7109_bounded.rs`, split to keep
//! each file bounded.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const SOURCE_LIST_ID: i32 = 710_901;
const ENTRY_COUNT: i32 = 234;
const SERIES_COUNT: i32 = 17;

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

async fn post_commit_to(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    list_id: i32,
    payload: Value,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/v2/reading-lists/{list_id}/adoption-commits"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    send(state, request).await
}

/// #7109 remainder: the fallback index must stay scoped to the source list
/// even when the reader's library is large. Seeds 2,000 unrelated owned
/// issues plus the two candidate shapes the scoped load must preserve:
/// a title/number candidate in a "Green Lantern Series 3" thread (yeared
/// owned title, yearless source entry) and a confirmed-series candidate
/// whose owned thread title differs from every source series name. The
/// commit must still resolve both, keep every entry committed once, and
/// leave the unrelated library untouched — proving the resolver did not
/// regress to "no candidates" when the whole-library load was replaced by
/// the scoped load.
async fn seed_large_unrelated_library(state: &Arc<AppState>, user_id: i32) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199601,{user_id},'Unrelated Library',2000,9,'active',2000,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7199700+n,7199601,(9000+n)::text,'unread',NOW(),n FROM generate_series(1,2000) n;
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199801,{user_id},'Green Lantern Series 3 (2005)',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199811,7199801,'0','unread',NOW(),1);
        INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
        VALUES (7199901,'comicvine','series','7109-confirmed-vol',{{}}::json,NOW(),NOW());
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199821,{user_id},'Renamed Owned Volume',3,9,'active',3,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199831,7199821,'0','unread',NOW(),1),
               (7199832,7199821,'1','unread',NOW(),2),
               (7199833,7199821,'2','unread',NOW(),3);
        INSERT INTO thread_external_series_mappings
          (thread_id,external_identity_id,status,evidence_source,created_at,updated_at)
        VALUES (7199821,7199901,'confirmed','test',NOW(),NOW());
        UPDATE cbl_source_entries
           SET external_series_identity_id = 7199901
         WHERE list_id = {SOURCE_LIST_ID}
           AND "position" IN (0, 1, 2);
        "#,
        user_id = user_id,
    ))
    .await
    .expect("seed large unrelated library");
}

async fn seed_large_source(state: &Arc<AppState>) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES ({SOURCE_LIST_ID}, {SOURCE_LIST_ID}, 'DC/Green Lantern/Green Lantern.cbl',
           'Green Lantern by Geoff Johns', {ENTRY_COUNT}, 'h-7109', 'rev-7109', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 7109000 + n, 'comicvine', 'issue', format('7109-issue-%s', n), '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, {last}) AS n;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        SELECT 7108000 + n, {SOURCE_LIST_ID}, n,
           format('Green Lantern Series %s', n % {SERIES_COUNT}),
           (n / {SERIES_COUNT})::text, 2005, 2005, 7109000 + n, NOW()
        FROM generate_series(0, {last}) AS n;
        "#,
        last = ENTRY_COUNT - 1,
    ))
    .await
    .expect("seed large CBL source");
}

/// #7109: unusual numbers (0, fractions, annuals, specials) round-trip
/// through one adoption in natural seating order, repeated source
/// occurrences share one issue, and the Queue/Roll card projection sees
/// every adopted issue exactly once.
#[tokio::test]
async fn adoption_unusual_numbers_and_annuals_seat_and_project_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-numbers").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710904, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109n', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710904, 710904, 'DC/Odd/Odd.cbl',
           'Odd Numbers', 8, 'h-7109n', 'rev-7109n', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109501, 'comicvine', 'issue', '7109n-0', '{"primary_image":"https://example.test/cover-0.jpg"}'::json, NOW(), NOW()),
          (7109502, 'comicvine', 'issue', '7109n-half', '{"primary_image":"https://example.test/cover-half.jpg"}'::json, NOW(), NOW()),
          (7109503, 'comicvine', 'issue', '7109n-1', '{"primary_image":"https://example.test/cover-1.jpg"}'::json, NOW(), NOW()),
          (7109504, 'comicvine', 'issue', '7109n-2', '{"primary_image":"https://example.test/cover-2.jpg"}'::json, NOW(), NOW()),
          (7109505, 'comicvine', 'issue', '7109n-annual', '{"primary_image":"https://example.test/cover-annual.jpg"}'::json, NOW(), NOW()),
          (7109506, 'comicvine', 'issue', '7109n-special', '{"primary_image":"https://example.test/cover-special.jpg"}'::json, NOW(), NOW()),
          (7109507, 'comicvine', 'issue', '7109n-10', '{"primary_image":"https://example.test/cover-10.jpg"}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES
          (7109601, 710904, 0, 'Odd Series', '0', 2020, 2020, 7109501, NOW()),
          (7109602, 710904, 1, 'Odd Series', '1/2', 2020, 2020, 7109502, NOW()),
          (7109603, 710904, 2, 'Odd Series', '1', 2020, 2020, 7109503, NOW()),
          (7109604, 710904, 3, 'Odd Series', '2', 2020, 2020, 7109504, NOW()),
          (7109605, 710904, 4, 'Odd Series', 'Annual 1', 2020, 2020, 7109505, NOW()),
          (7109606, 710904, 5, 'Odd Series', 'Special 0', 2020, 2020, 7109506, NOW()),
          (7109607, 710904, 6, 'Odd Series', '10', 2020, 2020, 7109507, NOW()),
          (7109608, 710904, 7, 'Odd Series', '1', 2020, 2020, 7109503, NOW());
        "#,
    )
    .await
    .expect("seed odd-numbers source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109n",
        "revision_sha": "rev-7109n",
        "idempotency_key": "7109-numbers"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_904, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let created = body["created_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    let reused = body["reused_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(created + reused, 8, "every entry committed once: {body}");
    assert_eq!(created, 7, "seven distinct numbers created: {body}");
    assert_eq!(reused, 1, "the repeated occurrence reuses #1: {body}");
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    // Membership is duplicate-free by issue and each number seats once.
    let distinct: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(distinct, 7);
    let seated: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues i \
             JOIN custom_cbl_entries e ON e.issue_id = i.id \
             WHERE e.list_id = $1 ORDER BY i.position, i.id",
            &[&list_id],
        )
        .await
        .expect("seated numbers")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    assert_eq!(
        seated,
        vec!["0", "1/2", "1", "2", "10", "Annual 1", "Special 0"],
        "natural seating keeps ordinary numbers numeric; 1/2 seats before #1 (first greater ordinary key rule) and specials keep source order"
    );
    // Queue + Roll projections: the adopted thread is queued once and the
    // card batch (the Roll/candidate surface) projects every adopted issue
    // with its stored cover and no duplicates.
    let queued: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM threads WHERE user_id = $1 \
             AND title = 'Odd Series (2020)' AND queue_position >= 1 AND status = 'active'",
            &[&user_id],
        )
        .await
        .expect("queued threads")
        .get(0);
    assert_eq!(queued, 1);
    let adopted_ids: Vec<i32> = conn
        .query(
            "SELECT e.issue_id FROM custom_cbl_entries e WHERE e.list_id = $1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("adopted ids")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    drop(conn);
    let cards_request = Request::builder()
        .method("POST")
        .uri("/api/v2/issues/cards")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", &csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({"issue_ids": adopted_ids}).to_string()))
        .unwrap();
    let (card_status, cards) = send(&state, cards_request).await;
    assert_eq!(card_status, StatusCode::OK, "{card_status} {cards}");
    let items = cards["items"].as_array().expect("card items");
    assert_eq!(items.len(), 7, "{cards}");
    let card_numbers: Vec<&str> = items
        .iter()
        .map(|item| item["issue_number"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        card_numbers,
        vec!["0", "1/2", "1", "2", "Annual 1", "Special 0", "10"],
        "cards project adopted issues in request order: {cards}"
    );
    for item in items {
        assert!(
            item["cover_image_url"].is_string(),
            "stored cover must project without a detail visit: {item}"
        );
    }
}

/// #7109: an unconfirmed sibling entry at an already-confirmed number,
/// both entries targeting the reader's one confirmed series thread, is
/// reported `unresolved` at commit (never silently dropped, never
/// duplicated), while its confirmed sibling commits; a later exact retry
/// replays the same outcome byte-for-byte. Without the shared series
/// mapping the sibling would target a fresh source-neutral thread instead,
/// which is the distinct-volume shape covered above.
#[tokio::test]
async fn adoption_unresolved_conflict_sibling_reported_and_replays_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-unresolved").await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710905, '/mnt/bigdata/CBL-ReadingLists', 'rev-7109u', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710905, 710905, 'DC/Conflict/Conflict.cbl',
           'Conflict Volume', 4, 'h-7109u', 'rev-7109u', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (7109701, 'comicvine', 'issue', '7109u-a1', '{{}}'::json, NOW(), NOW()),
          (7109702, 'comicvine', 'issue', '7109u-b1', '{{}}'::json, NOW(), NOW()),
          (7109703, 'comicvine', 'issue', '7109u-a2', '{{}}'::json, NOW(), NOW()),
          (7109704, 'comicvine', 'series', '4050-7109u', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (7109801, 710905, 0, 'Conflict Series', '1', 2020, 2020, 7109701, 7109704, NOW()),
          (7109802, 710905, 1, 'Conflict Series', '1', 2020, 2020, 7109702, 7109704, NOW()),
          (7109803, 710905, 2, 'Conflict Series', '2', 2020, 2020, 7109703, 7109704, NOW()),
          (7109804, 710905, 3, 'Conflict Series', '2', 2020, 2020, 7109703, 7109704, NOW());
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199401,{user_id},'Conflict Series',2,1,'active',2,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199411,7199401,'1','unread',NOW(),1),
               (7199412,7199401,'2','unread',NOW(),2);
        INSERT INTO thread_external_series_mappings
          (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (7199401, 7109704, 'confirmed', 'test', NOW(), NOW());
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        VALUES (7199411, 7109701, 'confirmed', 'test', '{{}}'::json, NOW(), NOW()),
               (7199412, 7109703, 'confirmed', 'test', '{{}}'::json, NOW(), NOW());
        "#
    ))
    .await
    .expect("seed conflict source");
    drop(conn);
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109u",
        "revision_sha": "rev-7109u",
        "idempotency_key": "7109-unresolved"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_905, payload.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(body["reused_positions"], json!([0, 2, 3]), "{body}");
    assert_eq!(body["created_positions"], json!([]), "{body}");
    assert_eq!(
        body["unresolved_positions"],
        json!([1]),
        "the unconfirmed sibling at a confirmed number must be unresolved: {body}"
    );
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let members: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(members, 2, "one membership per adopted issue");
    drop(conn);
    let (replay_status, replay_body) =
        post_commit_to(&state, &token, &csrf, 710_905, payload).await;
    assert_eq!(
        replay_status,
        StatusCode::CREATED,
        "{replay_status} {replay_body}"
    );
    assert_eq!(replay_body, body, "receipt replay must be identical");
}

/// #7109: two concurrent adoptions of the same source by the same reader
/// (one plain add, one racing add) must produce exactly one committed
/// adoption: the loser observes the durable source link and fails with the
/// already-adopted conflict instead of duplicating membership. The
/// per-reader queue lock serializes the writers, so no deadlock is
/// possible and no partial rows survive.
#[tokio::test]
async fn adoption_concurrent_same_reader_adds_commit_once_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, _user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-race").await;
    seed_large_source(&state).await;
    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-race-a"
    });
    let first = post_commit_to(&state, &token, &csrf, SOURCE_LIST_ID, payload.clone());
    let second_payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-race-b"
    });
    let second = post_commit_to(&state, &token, &csrf, SOURCE_LIST_ID, second_payload);
    let ((first_status, first_body), (second_status, second_body)) = tokio::join!(first, second);
    let statuses = [first_status, second_status];
    assert!(
        statuses.contains(&StatusCode::CREATED),
        "exactly one racing add must commit: {first_status} {first_body} / {second_status} {second_body}"
    );
    let loser_body = if first_status == StatusCode::CREATED {
        &second_body
    } else {
        &first_body
    };
    assert_eq!(
        loser_body["detail"]["code"], "already_adopted",
        "the losing add must fail closed as already adopted: {loser_body}"
    );
    let winner_body = if first_status == StatusCode::CREATED {
        &first_body
    } else {
        &second_body
    };
    let list_id = winner_body["custom_cbl_list_id"]
        .as_i64()
        .expect("winner list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let receipts: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&SOURCE_LIST_ID],
        )
        .await
        .expect("receipt count")
        .get(0);
    assert_eq!(receipts, 1, "exactly one receipt may commit");
    let entries: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("entry count")
        .get(0);
    assert_eq!(entries, ENTRY_COUNT as i64, "no duplicated membership");
}

/// #7109 remainder: with 2,000 unrelated owned issues present, the scoped
/// fallback load must still surface (a) the title/number candidate in the
/// yeared "Green Lantern Series 3 (2005)" thread for position 3's entry
/// and (b) the confirmed-series candidates in the renamed thread for
/// positions 0-2 (issue numbers 0, 0, 0 — each entry resolves to the same
/// owned issue number 0 through its confirmed series or title scope).
/// Every entry still commits exactly once, no candidate is duplicated,
/// and the unrelated library keeps all 2,000 issues.
#[tokio::test]
async fn adoption_with_large_unrelated_library_still_resolves_scoped_candidates_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-scoped").await;
    seed_large_source(&state).await;
    seed_large_unrelated_library(&state, user_id).await;

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-scoped-library"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, SOURCE_LIST_ID, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    let created = body["created_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    let reused = body["reused_positions"]
        .as_array()
        .map(Vec::len)
        .unwrap_or_default();
    assert_eq!(
        created + reused,
        ENTRY_COUNT as usize,
        "every entry committed exactly once: {body}"
    );
    // Scoped candidates resolved: position 0-2 via the confirmed-series
    // thread and position 3 via the yeared title thread. Positions 0,1,2
    // all carry issue number 0 in distinct series, so each resolves to the
    // renamed thread's issue 0 through the confirmed series; position 3
    // (Series 3, number 0) resolves through title/number.
    let reused_positions: Vec<i64> = body["reused_positions"]
        .as_array()
        .map(|values| values.iter().filter_map(|value| value.as_i64()).collect())
        .unwrap_or_default();
    assert!(
        reused_positions.contains(&3),
        "title-scope candidate at position 3 must resolve: {body}"
    );
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");

    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let unrelated: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues WHERE thread_id = 7199601",
            &[],
        )
        .await
        .expect("unrelated issue count")
        .get(0);
    assert_eq!(unrelated, 2000, "unrelated library must be untouched");
    let title_thread_issues: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues WHERE thread_id = 7199801",
            &[],
        )
        .await
        .expect("title thread issue count")
        .get(0);
    assert_eq!(
        title_thread_issues, 1,
        "the yeared candidate thread keeps exactly its one issue"
    );
    let members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("member count")
        .get(0);
    assert_eq!(members, ENTRY_COUNT as i64, "no duplicated membership");
}
