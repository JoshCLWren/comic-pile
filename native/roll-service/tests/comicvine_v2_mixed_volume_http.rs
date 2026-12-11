#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for mixed-volume ComicPile threads
//! (#6345). A thread is a reader-defined grouping: an issue may keep a
//! confirmed identity from a different ComicVine volume without becoming a
//! conflict, and reopening a volume must report those mappings as already
//! mapped while leaving the local thread and reading order intact.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use bytes::Bytes;
use comicpile_roll_service::outbound::RecordingFakeOutbound;
use comicpile_roll_service::AppState;
use comicvine_v2_support::*;
use serde_json::{json, Value};
use std::sync::Arc;

#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::test_state test_support::reset_for_test";

fn fake(state: &Arc<AppState>) -> &RecordingFakeOutbound {
    state
        .outbound
        .as_any()
        .downcast_ref::<RecordingFakeOutbound>()
        .expect("test state uses the recording fake outbound client")
}

/// Queue one canned ComicVine envelope (`status_code: 1`) for the next call.
fn provider_ok(state: &Arc<AppState>, mut payload: Value) {
    payload["status_code"] = json!(1);
    payload["error"] = json!("OK");
    fake(state).push_ok(
        http::StatusCode::OK,
        http::HeaderMap::new(),
        Bytes::from(payload.to_string()),
    );
}

fn provider_throttled(state: &Arc<AppState>, retry_after: &str) {
    let mut headers = http::HeaderMap::new();
    headers.insert("retry-after", retry_after.parse().unwrap());
    fake(state).push_ok(http::StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
}

fn roster_row(id: i64, number: &str, volume: i64) -> Value {
    json!({"id": id, "issue_number": number, "name": format!("Issue {number}"),
           "site_detail_url": format!("https://comicvine.gamespot.com/issue/4000-{id}/"),
           "volume": {"id": volume, "name": "Volume"}})
}

/// #6345: reopening a volume must not turn a sibling issue's mapping to a
/// different provider volume into a repair error. The local issue keeps its
/// confirmed identity (and cover) and is reported as already mapped; replay
/// stays idempotent and nothing is reorganised or reparented.
#[tokio::test]
async fn reopening_a_volume_keeps_cross_volume_issue_mappings_as_already_mapped() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-mixed-reopen").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    provider_ok(
        &state,
        json!({"results": {"id": 7700, "name": "Regular Volume"}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
            roster_row(7701, "1", 7700), roster_row(7702, "2", 7700), roster_row(7703, "3", 7700)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 7700})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let thread_id = body["thread_id"].as_i64().unwrap() as i32;
    let mut issue_ids = Vec::new();
    for position in 1..=3 {
        issue_ids.push(
            conn.query_one(
                "SELECT id FROM issues WHERE thread_id = $1 AND position = $2",
                &[&thread_id, &position],
            )
            .await
            .unwrap()
            .get::<_, i32>(0),
        );
    }

    // Remap issue 3 to a different ComicVine volume while leaving the other
    // two issue identities, the thread title and the reading order untouched.
    let annual_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', '8803', \
                     'https://comicvine.gamespot.com/issue/4000-8803/', \
                     '{\"volume\":{\"id\":8800,\"name\":\"Annual Volume\"}}'::json, now(), now()) \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE issue_external_identity_mappings SET status = 'rejected', \
            rejection_reason = 'remapped to annual volume' \
         WHERE issue_id = $1 AND status = 'confirmed'",
        &[&issue_ids[2]],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, evidence_json, \
             confidence, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'user_confirmed', '{}'::json, 1.0, now(), now())",
        &[&issue_ids[2], &annual_identity],
    )
    .await
    .unwrap();
    let before: Value = conn
        .query_one(
            "SELECT json_build_object( \
                'title', title, 'position', queue_position, 'status', status, \
                'progress', reading_progress, 'total', total_issues, \
                'remaining', issues_remaining, 'next', next_unread_issue_id, \
                'order', (SELECT array_agg(issue_number || ':' || position || ':' || status \
                            ORDER BY position, id) FROM issues WHERE thread_id = $1)) \
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);

    // Reopen the regular volume: all three rows are already mapped, including
    // the one whose confirmed identity belongs to another volume. No conflict.
    fake(&state).clear();
    provider_ok(
        &state,
        json!({"results": {"id": 7700, "name": "Regular Volume"}}),
    );
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
            roster_row(7701, "1", 7700), roster_row(7702, "2", 7700), roster_row(7703, "3", 7700)]}),
    );
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 7700})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_created"], false);
    assert_eq!(body["issues_skipped"], 3, "{body}");
    assert_eq!(body["issues_conflict"], 0, "{body}");
    assert!(
        body["issue_results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["outcome"] == "reused"),
        "every roster row is an already mapped reuse: {body}"
    );

    let still_confirmed: String = conn
        .query_one(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&issue_ids[2]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        still_confirmed, "8803",
        "the annual mapping is never overwritten"
    );
    let after: Value = conn
        .query_one(
            "SELECT json_build_object( \
                'title', title, 'position', queue_position, 'status', status, \
                'progress', reading_progress, 'total', total_issues, \
                'remaining', issues_remaining, 'next', next_unread_issue_id, \
                'order', (SELECT array_agg(issue_number || ':' || position || ':' || status \
                            ORDER BY position, id) FROM issues WHERE thread_id = $1)) \
             FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        before, after,
        "the local thread and reading order are unchanged"
    );

    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        threads, 1,
        "reopening a volume never creates a second thread"
    );
}

/// #6345: an explicit cross-volume confirmation on a distinct issue succeeds,
/// while a competing confirmed identity on the same issue is still refused.
/// A provider lookup failure never invalidates the local thread or order.
#[tokio::test]
async fn cross_volume_confirm_on_a_distinct_issue_keeps_sibling_identities() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-mixed-confirm").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "X-Men").await;
    let regular = issue(&conn, t, "1", 1).await;
    let annual = issue(&conn, t, "Annual 1", 2).await;
    let snapshot = conn
        .query_one(
            "SELECT json_build_object( \
                'title', title, 'position', queue_position, 'status', status, \
                'total', total_issues, 'remaining', issues_remaining, \
                'issues', (SELECT array_agg(id || ':' || issue_number || ':' || \
                                           position || ':' || status || ':' || \
                                           COALESCE(read_at::text, '') ORDER BY position, id) \
                           FROM issues WHERE thread_id = $1)) \
             FROM threads WHERE id = $1",
            &[&t],
        )
        .await
        .unwrap()
        .get::<_, Value>(0);

    let confirm = |issue_id: i32, provider_id: i32| {
        let path = format!("/api/v2/comicvine/issues/{issue_id}/identity:confirm");
        send(
            &state,
            call(
                "POST",
                &path,
                &token,
                &csrf,
                Some(json!({"comicvine_issue_id": provider_id})),
            ),
        )
    };
    let (status, body) = confirm(regular, 11_111).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "11111");
    // A differently numbered issue on another volume is not a conflict: the
    // thread-level association must never restrict its member issues.
    let (status, body) = confirm(annual, 22_222).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["comicvine_issue_id"], "22222");
    assert_eq!(
        body["confirmed_mappings"].as_array().unwrap().len(),
        1,
        "the annual issue has its own confirmed identity"
    );

    // A competing confirmed identity on the SAME issue is still refused.
    let (status, body) = confirm(annual, 33_333).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["detail"],
        "issue already has a confirmed comicvine identity"
    );
    let regular_id: String = conn
        .query_one(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = $1 AND m.status = 'confirmed'",
            &[&regular],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(regular_id, "11111", "the sibling identity is untouched");

    // A provider lookup failure leaves both mappings and the local order alone.
    set_key(true);
    provider_throttled(&state, "120");
    let (status, body) = send(
        &state,
        call(
            "POST",
            &format!("/api/v2/comicvine/issues/{annual}/metadata:refresh"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["outcome"], "rate_limited");
    assert_eq!(body["refreshed"], false);
    let ids: Vec<String> = conn
        .query(
            "SELECT e.external_id FROM issue_external_identity_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.issue_id = ANY($1) AND m.status = 'confirmed' ORDER BY e.external_id",
            &[&vec![regular, annual]],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(ids, vec!["11111".to_owned(), "22222".to_owned()]);
    let after = conn
        .query_one(
            "SELECT json_build_object( \
                'title', title, 'position', queue_position, 'status', status, \
                'total', total_issues, 'remaining', issues_remaining, \
                'issues', (SELECT array_agg(id || ':' || issue_number || ':' || \
                                           position || ':' || status || ':' || \
                                           COALESCE(read_at::text, '') ORDER BY position, id) \
                           FROM issues WHERE thread_id = $1)) \
             FROM threads WHERE id = $1",
            &[&t],
        )
        .await
        .unwrap()
        .get::<_, Value>(0);
    assert_eq!(
        snapshot, after,
        "no provider-driven reorganisation or queue change"
    );
}

/// Explainable search uses thread context and returns a sane score scale (#6348).
#[tokio::test]
async fn explainable_search_uses_thread_context_and_scores() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-explainable-context").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();

    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, user_id, total_issues, reading_progress)
             VALUES ('BPRD', 'issue', 1, 0, 'active', $1, 1, 'in_progress') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position)
         VALUES ($1, '1', 'unread', now(), 1)",
        &[&thread_id],
    )
    .await
    .unwrap();

    provider_ok(
        &state,
        json!({"number_of_total_results": 1, "results": [
            {"id": 9001, "name": "B.P.R.D.", "publisher": {"name": "Dark Horse"}, "start_year": 2002,
             "count_of_issues": 10, "site_detail_url": "https://comicvine.gamespot.com/volume/4050-9001/",
             "image": {"medium_url": "https://img.example/9001.jpg"}, "aliases": ["BPRD"]}
        ]}),
    );

    let (status, body) = send(
        &state,
        call(
            "GET",
            &format!("/api/v2/comicvine/search/series/explainable?q=BPRD&thread_id={thread_id}&limit=10&offset=0"),
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["used_thread_context"], json!(true));
    assert_eq!(body["candidates"][0]["comicvine_volume_id"], json!(9001));
    let score = body["candidates"][0]["score"].as_f64().unwrap();
    assert!(score > 0.1, "score should be on 0-1 scale, got {score}");
    assert!(
        score <= 1.0,
        "score should be clamped to <= 1.0, got {score}"
    );
    let evidence = body["candidates"][0]["evidence"].as_array().unwrap();
    assert!(!evidence.is_empty(), "expected evidence");
    assert!(body["summary"]["saved"].is_number());
    assert!(body["summary"]["unchanged"].is_number());
    assert!(body["summary"]["unresolved"].is_number());
    assert!(body["summary"]["conflict"].is_number());
}

/// Non-match returns reason, next steps and summary counts (#6348).
#[tokio::test]
async fn explainable_search_non_match_returns_reason_and_summary() {
    let (state, token, csrf, _user_id, _guard) = setup_user("cvv2-explainable-nomatch").await;
    set_key(true);

    provider_ok(&state, json!({"number_of_total_results": 0, "results": []}));

    let (status, body) = send(
        &state,
        call(
            "GET",
            "/api/v2/comicvine/search/series/explainable?q=zzzzzz-nope&limit=10&offset=0",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["candidates"].as_array().unwrap().len(), 0);
    assert!(body["reason"].as_str().unwrap().contains("No matching"));
    let steps = body["next_steps"].as_array().unwrap();
    assert!(steps
        .iter()
        .any(|s| s.as_str().unwrap().contains("different series name")));
    assert!(steps.iter().any(|s| s.as_str().unwrap().contains("URL")));
    assert_eq!(body["summary"]["saved"], json!(0));
    assert_eq!(body["summary"]["unchanged"], json!(0));
    assert_eq!(body["summary"]["unresolved"], json!(1));
    assert_eq!(body["summary"]["conflict"], json!(0));
}
