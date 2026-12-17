#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Focused #7109 remainder regression: the owned-issue fallback index is
//! scoped to the source list's own title/number pairs and confirmed
//! ComicVine volume/issue pairs. Unmatched ASCII issue numbers do not
//! transfer even from Unicode titles or large confirmed volumes. Sibling of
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

#[path = "fixtures/cbl/adoption_fallback_observer.rs"]
mod adoption_fallback_observer;
use adoption_fallback_observer::{FallbackRows, SqlCapture};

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
/// even when the reader's library is large. Seeds unrelated owned
/// issues plus the two candidate shapes the scoped load must preserve:
/// title/number candidates that each require one Unicode normalization field
/// and a confirmed-series candidate whose owned title differs from every source series
/// name. The commit must still resolve the title candidate, keep every
/// entry committed once, and leave the unrelated library untouched —
/// proving the resolver did not regress to "no candidates" when the
/// whole-library load was replaced by the scoped load.
async fn seed_large_unrelated_library(
    state: &Arc<AppState>,
    user_id: i32,
    other_user_id: i32,
    growth: i32,
) {
    let conn = db::checkout(state).await.expect("seed connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199601,{user_id},'Unrelated K Library',{growth},9,'active',{growth},'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7197000+n,7199601,(9000+n)::text,'unread',NOW(),n FROM generate_series(1,{growth}) n;
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199841,{user_id},'Green Lantern Series 16',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199851,7199841,'13','unread',NOW(),1);
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199801,{user_id},'Green Lantern K Crossover (2005)',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199811,7199801,'0','unread',NOW(),1);
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199860,{user_id},'ASCII Crossover',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199861,7199860,'1 2','unread',NOW(),1);
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199870,{other_user_id},'ASCII Crossover',1,9,'active',1,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199871,7199870,'1 2','unread',NOW(),1);
        UPDATE cbl_source_entries SET series_name='Green Lantern K Crossover'
        WHERE list_id={SOURCE_LIST_ID} AND "position"=3;
        UPDATE cbl_source_entries SET series_name='ASCII Crossover', issue_number='1 2'
        WHERE list_id={SOURCE_LIST_ID} AND "position"=4;
        INSERT INTO external_identities (id,provider,entity_type,external_id,metadata_json,created_at,updated_at)
        VALUES (7199901,'comicvine','series','7109-confirmed-vol','{{}}'::json,NOW(),NOW());
        INSERT INTO threads (id,user_id,title,issues_remaining,queue_position,status,total_issues,reading_progress,created_at)
        VALUES (7199821,{user_id},'Renamed Owned Volume',{growth}+3,9,'active',{growth}+3,'not_started',NOW());
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        VALUES (7199831,7199821,'0','unread',NOW(),1),
               (7199832,7199821,'1','unread',NOW(),2),
               (7199833,7199821,'2','unread',NOW(),3);
        INSERT INTO issues (id,thread_id,issue_number,status,created_at,position)
        SELECT 7195000+n,7199821,(9000+n)::text,'unread',NOW(),n+3 FROM generate_series(1,{growth}) n;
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
/// fallback load must still surface the title/number candidates at positions
/// 3 and 4 (and the confirmed-series rows for positions 0-2). Every entry still
/// commits exactly once and the unrelated library keeps its owned issues.
#[tokio::test]
async fn adoption_with_large_unrelated_library_still_resolves_scoped_candidates_7109() {
    use comicpile_roll_service::issue_identity::{
        normalize_series_title_for_match, normalize_title_number,
    };
    assert_eq!(
        normalize_series_title_for_match("Green Lantern K Crossover (2005)"),
        normalize_series_title_for_match("Green Lantern K Crossover")
    );
    assert_eq!(normalize_title_number("1 2"), normalize_title_number("1 2"));
    let _observer = FallbackRows::install();
    let small = assert_scoped_transfer(10).await;
    let large = assert_scoped_transfer(2000).await;
    assert_eq!(
        small, large,
        "unrelated growth must not change receipt or membership"
    );
}

async fn assert_scoped_transfer(growth: i32) -> (Value, Vec<(String, String)>) {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-scoped").await;
    let (_, _, other_user_id) = test_support::seeded_user::seed_user(&state, "cp-7109-other").await;
    seed_large_source(&state).await;
    seed_large_unrelated_library(&state, user_id, other_user_id, growth).await;
    FallbackRows::take();

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109",
        "revision_sha": "rev-7109",
        "idempotency_key": "7109-scoped-library"
    });
    SqlCapture::begin();
    let (status, body) =
        post_commit_to(&state, &token, &csrf, SOURCE_LIST_ID, payload.clone()).await;
    let capture = SqlCapture::end();
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");
    assert!(capture.committed && !capture.in_transaction);
    assert_eq!(
        capture.whole_volume_preloads, 0,
        "unexpected full roster query"
    );
    assert_eq!(
        capture.paired_fallback_queries, 2,
        "SQL capture must see both fallback statements"
    );
    assert!(
        (10..=comicpile_roll_service::issue_identity::ADOPTION_COMMIT_MAX_STATEMENTS)
            .contains(&capture.commands),
        "growth={growth} PostgreSQL commands={}",
        capture.commands
    );
    let transfers = FallbackRows::take();
    assert_eq!(
        transfers,
        vec![(2, 1)],
        "raw title/volume rows transferred with {growth} unrelated issues \
         and {growth} nonmatching issues in the confirmed volume"
    );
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
        reused_positions.contains(&3) && reused_positions.contains(&4),
        "each independent Unicode crossover must reuse its owned issue: {body}"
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
    assert_eq!(
        unrelated,
        i64::from(growth),
        "unrelated library must be untouched"
    );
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
    let rows = conn
        .query(
            "SELECT i.id, t.title, i.issue_number
             FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id
             JOIN threads t ON t.id = i.thread_id
             WHERE e.list_id = $1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("ordered membership");
    let membership: Vec<i32> = rows.iter().map(|row| row.get(0)).collect();
    assert_eq!(&membership[..3], &[7199831, 7199811, 7199861]);
    assert!(!membership.contains(&7199851), "cross-pair decoy");
    assert!(!membership.contains(&7199871), "other reader's issue");
    assert_eq!(
        membership
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        membership.len(),
        "exactly one member per canonical issue"
    );
    drop(conn);
    let (replay_status, replay) =
        post_commit_to(&state, &token, &csrf, SOURCE_LIST_ID, payload).await;
    assert_eq!(replay_status, StatusCode::CREATED);
    assert_eq!(replay, body, "receipt replay must preserve the response");
    assert_eq!(body["selections"]["adopted_issue_ids"], json!(membership));
    let members = membership.len();
    // Positions 0-2 all carry issue number 0 and resolve through the one
    // confirmed series to the same owned issue, so membership dedupes to
    // 232 distinct issues for 234 positions (canonical dedup by issue).
    assert_eq!(
        members,
        ENTRY_COUNT as usize - 2,
        "membership dedupes shared confirmed-series resolutions"
    );
    let ordered_keys = rows
        .iter()
        .map(|row| (row.get::<_, String>(1), row.get::<_, String>(2)))
        .collect();
    // Independent transactions can allocate different surrogate IDs to newly
    // created issues. Compare every logical position across fixtures; the
    // full ID sequence remains checked against each individual receipt.
    let mut comparable_receipt = body;
    comparable_receipt["selections"]
        .as_object_mut()
        .expect("receipt selections")
        .remove("adopted_issue_ids");
    (comparable_receipt, ordered_keys)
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
