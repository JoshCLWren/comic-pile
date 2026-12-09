#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the volume-qualified single-issue
//! ComicVine import (`POST /api/v2/comicvine/issues:import` with
//! `comicvine_volume_id`), issue #6417.
//!
//! The import joins the one owned thread confirmed to that ComicVine series
//! instead of creating a second near-duplicate series: the issue is seated in
//! natural order, the thread's tracking counters and next unread issue are
//! re-derived, the Queue slot stays valid, an occupied issue number answers a
//! structured 409 without writing, and a newly created thread records the
//! confirmed mapping so the next issue of that volume joins it.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

// ---------------------------------------------------------------------------
// Volume-qualified single-issue import (issue #6417).
// ---------------------------------------------------------------------------

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

/// Confirm one ComicVine series identity on an owned thread.
async fn series_mapping(conn: &Conn, thread_id: i32, volume: &str) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = NOW() RETURNING id",
            &[&volume],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, NOW(), NOW())",
        &[&thread_id, &identity],
    )
    .await
    .unwrap();
}

/// A volume-qualified import joins the single owned thread confirmed to that
/// ComicVine series: natural issue order, re-derived tracking, and a reopened
/// Queue slot. Both `4050-<id>` and the bare id normalize to the same volume.
#[tokio::test]
async fn import_issue_joins_the_confirmed_series_thread_by_volume() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-joinvol").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let series_thread = thread(&conn, user_id, "Owned Series").await;
    let first = issue(&conn, series_thread, "1", 1).await;
    let third = issue(&conn, series_thread, "3", 2).await;
    conn.execute(
        "UPDATE issues SET status = 'read', read_at = NOW() WHERE id = ANY($1)",
        &[&vec![first, third]],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE threads SET status = 'completed', queue_position = 0, total_issues = 2, \
         issues_remaining = 0, next_unread_issue_id = NULL, reading_progress = 'completed' \
         WHERE id = $1",
        &[&series_thread],
    )
    .await
    .unwrap();
    series_mapping(&conn, series_thread, "4242").await;

    let path = "/api/v2/comicvine/issues:import";
    let (status, body) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "Near Duplicate", "comicvine_issue_id": 7001,
                "issue_number": "2", "comicvine_volume_id": "4050-4242"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], series_thread);
    let imported = body["issue_id"].as_i64().unwrap() as i32;

    // The bare numeric form joins the same confirmed mapping.
    let (status, second) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "Different Title", "comicvine_issue_id": 7002,
                "issue_number": "4", "comicvine_volume_id": 4242
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second:?}");
    assert_eq!(second["thread_id"], series_thread);

    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&series_thread],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(numbers, ["1", "2", "3", "4"]);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the import must not create a second series");
    let title: String = conn
        .query_one("SELECT title FROM threads WHERE id = $1", &[&series_thread])
        .await
        .unwrap()
        .get(0);
    assert_eq!(title, "Owned Series");
    let row = conn
        .query_one(
            "SELECT status, queue_position, total_issues, issues_remaining, \
                    next_unread_issue_id FROM threads WHERE id = $1",
            &[&series_thread],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "active");
    assert_eq!(
        row.get::<_, i32>(1),
        1,
        "a completed thread reopens at the front"
    );
    assert_eq!(row.get::<_, Option<i32>>(2), Some(4));
    assert_eq!(row.get::<_, Option<i32>>(3), Some(2));
    assert_eq!(row.get::<_, Option<i32>>(4), Some(imported));
    let mappings: i64 = conn
        .query_one(
            "SELECT count(*) FROM thread_external_series_mappings WHERE thread_id = $1",
            &[&series_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mappings, 1, "joining reuses the confirmed series mapping");
}

/// An occupied issue number in the joined thread is a structured 409 and the
/// transaction writes nothing.
#[tokio::test]
async fn import_issue_occupied_number_in_joined_thread_conflicts_without_writing() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-joinconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let series_thread = thread(&conn, user_id, "Conflict Series").await;
    let existing = issue(&conn, series_thread, "2", 1).await;
    series_mapping(&conn, series_thread, "5151").await;
    let before: (i64, i64, Option<i32>, i32) = {
        let row = conn
            .query_one(
                "SELECT (SELECT count(*) FROM issues WHERE thread_id = $1), \
                        (SELECT count(*) FROM issue_external_identity_mappings), \
                        total_issues, issues_remaining FROM threads WHERE id = $1",
                &[&series_thread],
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
                "title": "Conflict", "comicvine_issue_id": 7101,
                "issue_number": "2", "comicvine_volume_id": "4050-5151"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], series_thread);
    assert_eq!(detail["thread_title"], "Conflict Series");
    assert_eq!(detail["issue_number"], "2");
    assert_eq!(detail["existing_issue_id"], existing);

    let after: (i64, i64, Option<i32>, i32) = {
        let row = conn
            .query_one(
                "SELECT (SELECT count(*) FROM issues WHERE thread_id = $1), \
                        (SELECT count(*) FROM issue_external_identity_mappings), \
                        total_issues, issues_remaining FROM threads WHERE id = $1",
                &[&series_thread],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2), row.get(3))
    };
    assert_eq!(after, before, "a conflict must write nothing");
    let identity: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '7101'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identity, 0);
}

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

/// A new thread records its confirmed volume mapping, so the next issue of the
/// same volume joins it instead of creating another series.
#[tokio::test]
async fn import_issue_records_the_volume_mapping_for_the_next_issue() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-recordvol").await;
    set_key(false);
    let path = "/api/v2/comicvine/issues:import";
    let (status, first) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "Recorded Series", "comicvine_issue_id": 7201,
                "issue_number": "1", "comicvine_volume_id": "4050-6000"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first:?}");
    let thread_id = first["thread_id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    let mapped: (String, String) = {
        let row = conn
            .query_one(
                "SELECT e.external_id, m.status FROM thread_external_series_mappings m \
                 JOIN external_identities e ON e.id = m.external_identity_id \
                 WHERE m.thread_id = $1",
                &[&thread_id],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1))
    };
    assert_eq!(mapped, ("6000".to_string(), "confirmed".to_string()));

    let (status, second) = send(
        &state,
        call(
            "POST",
            path,
            &token,
            &csrf,
            Some(json!({
                "title": "Recorded Series Again", "comicvine_issue_id": 7202,
                "issue_number": "2", "comicvine_volume_id": 6000
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second:?}");
    assert_eq!(second["thread_id"], thread_id);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1);
}

/// Several owned threads confirmed to one volume are ambiguous: the import
/// keeps creating a new thread instead of guessing.
#[tokio::test]
async fn import_issue_with_ambiguous_volume_mappings_creates_a_new_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-ambiguousvol").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let left = thread(&conn, user_id, "Left").await;
    let right = thread(&conn, user_id, "Right").await;
    series_mapping(&conn, left, "7000").await;
    series_mapping(&conn, right, "7000").await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Ambiguous", "comicvine_issue_id": 7301,
                "issue_number": "1", "comicvine_volume_id": "4050-7000"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let created = body["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(created, left);
    assert_ne!(created, right);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 3);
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

/// Joining a thread that already belongs to the selected reading order keeps a
/// single membership and a dense position sequence.
#[tokio::test]
async fn import_issue_into_a_joined_thread_keeps_one_reading_order_membership() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-joinorder").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let series_thread = thread(&conn, user_id, "Ordered Series").await;
    issue(&conn, series_thread, "1", 1).await;
    let other = thread(&conn, user_id, "Other").await;
    series_mapping(&conn, series_thread, "8000").await;
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Order') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    for (thread_id, position) in [(series_thread, 1), (other, 2)] {
        conn.execute(
            "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
             VALUES ($1, $2, $3)",
            &[&order, &thread_id, &position],
        )
        .await
        .unwrap();
    }

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Ordered Series", "comicvine_issue_id": 7401,
                "issue_number": "2", "comicvine_volume_id": "4050-8000",
                "reading_order_id": order
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], series_thread);
    assert_eq!(body["reading_order_id"], order);
    assert_eq!(body["position"], 2);
    assert_eq!(body["total_items"], 2);
    let items: Vec<(i32, i32)> = conn
        .query(
            "SELECT thread_id, position FROM reading_order_items \
             WHERE reading_order_id = $1 ORDER BY position",
            &[&order],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(items, vec![(other, 1), (series_thread, 2)]);
    let memberships: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_order_items \
             WHERE reading_order_id = $1 AND thread_id = $2",
            &[&order, &series_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(memberships, 1);
}
