#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for the single-issue ComicVine import
//! recognizing an existing series by its dialog/CBL title (#6491).
//!
//! Series adopted before confirmed volume mappings existed still must not gain
//! a silent duplicate: the import joins the one matching thread, answers a
//! structured conflict when its issue number is occupied, and names every
//! candidate when several threads match. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::http::StatusCode;
use comicvine_v2_support::*;
use serde_json::json;

fn import_body(
    title: &str,
    issue_id: i32,
    number: &str,
    volume: Option<&str>,
) -> serde_json::Value {
    let mut body = json!({
        "title": title,
        "comicvine_issue_id": issue_id,
        "issue_number": number,
    });
    if let Some(volume) = volume {
        body["comicvine_volume_id"] = json!(volume);
    }
    body
}

/// A CBL-adopted thread titled "CBL: <series> (<year>)" joins the dialog's
/// "series (year)" title, so the issue maps into it and records the volume.
#[tokio::test]
async fn import_issue_joins_an_unmapped_cbl_series_thread_by_title() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titlejoin").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let series_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    issue(&conn, series_thread, "1", 1).await;
    issue(&conn, series_thread, "5", 2).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(import_body("Gambit (1999)", 66893, "2", Some("4050-9111"))),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], series_thread);
    let created = body["issue_id"].as_i64().unwrap() as i32;
    let created_row = conn
        .query_one(
            "SELECT thread_id, issue_number FROM issues WHERE id = $1",
            &[&created],
        )
        .await
        .unwrap();
    assert_eq!(created_row.get::<_, i32>(0), series_thread);
    assert_eq!(created_row.get::<_, String>(1), "2");
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the title match must reuse the existing thread");
    let mapping: Option<String> = conn
        .query_opt(
            "SELECT e.external_id FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed'",
            &[&series_thread],
        )
        .await
        .unwrap()
        .map(|row| row.get(0));
    assert_eq!(
        mapping,
        Some("9111".to_string()),
        "joining an unmapped thread records the confirmed volume"
    );
}

/// The title-matched thread already owns the issue number: answer a structured
/// 409 that names the thread and issue instead of writing anything.
#[tokio::test]
async fn import_issue_occupied_number_in_title_matched_thread_conflicts_without_writing() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titleconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let series_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing = issue(&conn, series_thread, "5", 1).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(import_body("Gambit (1999)", 66893, "5", Some("4050-9111"))),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], series_thread);
    assert_eq!(detail["thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["existing_issue_id"], existing);
    let issues: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&series_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 1, "a conflict must write nothing");
    let identities: i64 = conn
        .query_one(
            "SELECT count(*) FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '66893'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(identities, 0);
}

/// Two existing threads match the dialog title: name both in a structured
/// conflict instead of creating a third duplicate.
#[tokio::test]
async fn import_issue_with_multiple_title_matches_conflicts_without_creating_a_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titleduplicates").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let left = thread(&conn, user_id, "Astonishing X-Men (1999)").await;
    let right = thread(&conn, user_id, "CBL: Astonishing X-Men (1999)").await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(import_body("Astonishing X-Men (1999)", 105554, "1", None)),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "existing_series_conflict");
    let mut matched: Vec<i32> = detail["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|thread| thread["thread_id"].as_i64().unwrap() as i32)
        .collect();
    matched.sort_unstable();
    let mut expected = vec![left, right];
    expected.sort_unstable();
    assert_eq!(matched, expected);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        threads, 2,
        "ambiguous title matches must not add a duplicate"
    );
}

/// A same-titled thread already confirmed to a different ComicVine volume is a
/// different series, so the import creates its own thread rather than joining
/// the wrong series.
#[tokio::test]
async fn import_issue_does_not_join_a_same_titled_thread_mapped_to_another_volume() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-titleothervol").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let other_series = thread(&conn, user_id, "Gambit (1999)").await;
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '1111', '{}'::json, NOW(), NOW()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, NOW(), NOW())",
        &[&other_series, &identity],
    )
    .await
    .unwrap();

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(import_body("Gambit (1999)", 66893, "1", Some("4050-2222"))),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let created = body["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(
        created, other_series,
        "a different confirmed volume must not be joined by title"
    );
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 2);
}
