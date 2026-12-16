#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused #7109 remainder regression: the owned-issue fallback index is
//! scoped to the source list's own title/number pairs and confirmed
//! ComicVine series, so its transfer stays bounded regardless of how large
//! the reader's unrelated library is. Sibling of
//! `cbl_adoption_shapes_numbers_7109.rs`, split to keep each file bounded.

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

/// #7109 remainder: the fallback index must stay scoped to the source list
/// even when the reader's library is large. Seeds 2,000 unrelated owned
/// issues plus the two candidate shapes the scoped load must preserve:
/// a title/number candidate in a yeared "Green Lantern Series 3" thread
/// (yeared owned title, yearless source entry) and a confirmed-series
/// candidate whose owned thread title differs from every source series
/// name. The commit must still resolve the title candidate, keep every
/// entry committed once, and leave the unrelated library untouched —
/// proving the resolver did not regress to "no candidates" when the
/// whole-library load was replaced by the scoped load.
async fn seed_large_unrelated_library(state: &Arc<AppState>, user_id: i32) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199601,{user_id},'Unrelated Library',2000,9,'active',2000,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7197000+n,7199601,(9000+n)::text,'unread',NOW(),n FROM generate_series(1,2000) n;
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199801,{user_id},'Green Lantern Series 3 (2005)',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199811,7199801,'0','unread',NOW(),1);
        INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
        VALUES (7199901,'comicvine','series','7109-confirmed-vol','{{}}'::json,NOW(),NOW());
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
    ))
    .await
    .expect("seed large unrelated library");
}

/// #7109 remainder: with 2,000 unrelated owned issues present, the scoped
/// fallback load must still surface the title/number candidate in the
/// yeared "Green Lantern Series 3 (2005)" thread for position 3's entry
/// (and the confirmed-series rows for positions 0-2). Every entry still
/// commits exactly once and the unrelated library keeps all 2,000 issues.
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
    // Positions 0-2 all carry issue number 0 and resolve through the one
    // confirmed series to the same owned issue, so membership dedupes to
    // 232 distinct issues for 234 positions (canonical dedup by issue).
    assert_eq!(
        members,
        ENTRY_COUNT as i64 - 2,
        "membership dedupes shared confirmed-series resolutions"
    );
}

/// #7109 remainder: a candidate whose raw title/number differ from the Rust
/// normalized key only by Unicode folding must still be found. Rust folds
/// `İ` (U+0130) to `i` + combining dot and treats U+202F (narrow no-break
/// space) as whitespace; the old SQL prefilter used locale-dependent
/// `lower()` and rewrote only U+00A0, so it silently dropped this row and
/// left the entry unresolved instead of reusing the original unmapped owned
/// issue. The source entry carries an unknown ComicVine issue identity, as
/// real producer entries do, so resolution reaches the title/number fallback.
async fn seed_unicode_fold_source(state: &Arc<AppState>) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (710903, 'fixture', 'rev-7109-fold', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (710903, 710903, 'TR/İstanbul.cbl', 'İstanbul', 1,
                'h-7109-fold', 'rev-7109-fold', TRUE, NOW(), NOW());
        -- Real CBL source entries always carry a ComicVine issue identity
        -- (see source_231.json and seed_large_source); without it the resolver
        -- returns `ambiguous_no_comicvine_id` before any fallback runs.
        -- This identity is deliberately unknown/unmapped locally so only the
        -- title/number fallback can resolve the entry.
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (7199930, 'comicvine', 'issue', '7109-fold-issue', '{}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, created_at)
        VALUES (7108030, 710903, 0, 'İstanbul', E'1\u202f2', 2005, 2005, 7199930, NOW());
        "#,
    )
    .await
    .expect("seed unicode-fold source");
}

#[tokio::test]
async fn scoped_fallback_keeps_unicode_fold_candidates_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = test_support::seeded_user::seed_user(&state, "cp-7109-fold").await;
    seed_unicode_fold_source(&state).await;
    let conn = db::checkout(&state).await.expect("seed connection");
    // The owned issue is deliberately unmapped: no external identity ties it
    // to the source entry, so only title/number fallback can resolve it.
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199902,{user_id},'İstanbul',1,1,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199912,7199902,E'1\u202f2','unread',NOW(),1);
        "#,
    ))
    .await
    .expect("seed unmapped owned issue");
    drop(conn);

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109-fold",
        "revision_sha": "rev-7109-fold",
        "idempotency_key": "7109-unicode-fold"
    });
    let (status, body) = post_commit_to(&state, &token, &csrf, 710_903, payload).await;
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert_eq!(body["reused_positions"], json!([0]), "{body}");
    assert_eq!(body["created_positions"], json!([]), "{body}");
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");

    // The commit creates a new owned list; 710903 is only the CBL source list
    // id. Sibling suites read the adopted list id from the response.
    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");
    let member: i64 = conn
        .query_one(
            "SELECT issue_id::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("member issue")
        .get(0);
    assert_eq!(
        member, 7199912,
        "must reuse the original unmapped owned issue ID, not create a duplicate"
    );
    let owned: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM issues WHERE thread_id = 7199902",
            &[],
        )
        .await
        .expect("owned issue count")
        .get(0);
    assert_eq!(owned, 1, "the fallback must not materialize a second issue");
}
