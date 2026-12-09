#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for duplicate-series conflicts in the
//! single-issue ComicVine import (#6491): a same-titled owned thread already
//! holding the issue number, and an ambiguous volume mapping where one thread
//! owns it, both answer a structured 409 naming that thread instead of creating
//! another duplicate. Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable
//! local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

/// A same-titled owned thread already holding the issue number is a structured
/// 409 naming that thread and issue, even without a series mapping; nothing is
/// written and no duplicate thread is created (#6491).
#[tokio::test]
async fn import_issue_same_title_occupied_number_conflicts_without_writing() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titleconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing_issue = issue(&conn, existing_thread, "5", 1).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999)", "comicvine_issue_id": 66893,
                "issue_number": "5"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], existing_thread);
    assert_eq!(detail["thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["issue_number"], "5");
    assert_eq!(detail["existing_issue_id"], existing_issue);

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
        "the conflict must not create a duplicate thread"
    );
    let issues: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 1);
    let identity: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '66893'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identity, 0);
}

/// Several owned threads confirmed to one volume: when one already owns the
/// issue number, the import reports that thread as the conflict instead of
/// creating yet another duplicate (#6491).
#[tokio::test]
async fn import_issue_ambiguous_volume_mapping_reports_the_thread_owning_the_number() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-ambiguousconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let left = thread(&conn, user_id, "Left Series").await;
    let right = thread(&conn, user_id, "Right Series").await;
    let existing = issue(&conn, right, "1", 1).await;
    series_mapping(&conn, left, "7100").await;
    series_mapping(&conn, right, "7100").await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Ambiguous Conflict", "comicvine_issue_id": 7501,
                "issue_number": "1", "comicvine_volume_id": "4050-7100"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], right);
    assert_eq!(detail["thread_title"], "Right Series");
    assert_eq!(detail["existing_issue_id"], existing);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2, "no third duplicate thread");
    let identity: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '7501'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identity, 0);
}
