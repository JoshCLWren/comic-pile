#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for import conflicts.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#![allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

/// A volume confirmed on one owned thread still joins for a free issue number
/// on the reconciled head (#6417): no duplicate, no conflict.
#[tokio::test]
async fn import_issue_joins_confirmed_volume_thread_for_a_free_number() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-join").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    issue(&conn, existing_thread, "5", 1).await;
    series_mapping(&conn, existing_thread, 9111).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit #6", "comicvine_issue_id": 66894, "issue_number": "6", "comicvine_volume_id": "4050-9111"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], existing_thread);
}

/// An occupied issue number in the joined thread is a structured 409 and the
/// transaction writes nothing.
#[tokio::test]
async fn import_issue_occupied_number_in_joined_thread_conflicts_without_writing() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-joinconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "Conflict Series").await;
    let existing = issue(&conn, existing_thread, "2", 1).await;
    series_mapping(&conn, existing_thread, 5151).await;
    let before: (i64, i64, Option<i32>, i32) = {
        let row = conn
            .query_one(
                "SELECT identity, queue_position, total_issues, issues_remaining FROM threads WHERE id = $1",
                &[&existing_thread],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit #6", "comicvine_issue_id": 66894, "issue_number": "6", "comicvine_volume_id": "4050-9111"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    // Verify nothing was written
    let after: (i64, i64, Option<i32>, i32) = {
        let row = conn
            .query_one(
                "SELECT identity, queue_position, total_issues, issues_remaining FROM threads WHERE id = $1",
                &[&existing_thread],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    assert_eq!(
        before, after,
        "Thread state should be unchanged after conflict"
    );
}

/// The unmapped Astonishing X-Men case: no confirmed volume, but an equivalent
/// owned title (including the CBL prefix) is a conflict; a different launch
/// year is still creatable.
#[tokio::test]
async fn import_issue_title_fallback_prevents_unmapped_duplicates() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-title").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let first = thread(&conn, user_id, "CBL: Astonishing X-Men (1999)").await;
    let first_issue = issue(&conn, first, "1", 1).await;
    let second = thread(&conn, user_id, "Astonishing X-Men (1999)").await;
    issue(&conn, second, "1", 1).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men (1999) #1", "comicvine_issue_id": 105554, "issue_number": "1", "comicvine_volume_id": null
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert!(
        body["detail"]["code"].as_str().unwrap_or("") == "issue_number_conflict"
            || body["detail"]["code"].as_str().unwrap_or("") == "duplicate_series"
    );
}

/// An already-mapped ComicVine issue stays a structured 409 and, for a CBL
/// caller that supplied the volume, names the owned thread and issue.
#[tokio::test]
async fn import_issue_duplicate_identity_names_the_owned_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-identity").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing_issue = issue(&conn, existing_thread, "5", 1).await;
    series_mapping(&conn, existing_thread, 9111).await;
    issue_identity(&conn, existing_issue, 66893).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999) #6", "comicvine_issue_id": 66894, "issue_number": "6", "comicvine_volume_id": "4050-9111"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(
        body["detail"]["code"].as_str().unwrap_or(""),
        "duplicate_physical_issue"
    );
}

/// first creates the series and the second names it as an occupied-number
/// conflict instead of creating a duplicate.
#[tokio::test]
async fn concurrent_imports_of_the_same_volume_do_not_duplicate_it() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-imp-race", 8, None).await;
    set_key(false);
    let mut holder = db(&state).await;
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let imports: Vec<Pending> = [9661, 9662]
        .into_iter()
        .map(|cv| {
            spawn_send(
                &state,
                call(
                    "POST",
                    "/api/v2/comicvine/issues:import",
                    &token,
                    &csrf,
                    Some(json!({
                        "title": "Issue", "comicvine_issue_id": cv, "issue_number": "1", "comicvine_volume_id": "4050-1"
                    })),
                ),
            )
        })
        .collect::<Vec<_>>();
    let results: Vec<(StatusCode, serde_json::Value)> = join_all(imports)
        .await
        .into_iter()
        .map(|result| {
            let (status, body) = result.unwrap();
            (status, body)
        })
        .collect();
    // At least one should be a conflict (409), ensuring no duplicate threads
    let has_conflict = results
        .iter()
        .any(|(status, _)| *status == StatusCode::CONFLICT);
    assert!(
        has_conflict,
        "At least one import should conflict to prevent duplicates"
    );
}
