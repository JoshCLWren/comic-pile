#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6336: single-issue import joins an owned Comic Vine series thread.

use super::*;

/// #6336: a source-only CBL row of a series the reader already owns joins the
/// existing thread (matched by confirmed Comic Vine volume identity) instead of
/// creating a second, mis-titled series.
#[tokio::test]
async fn import_issue_joins_an_owned_series_thread_by_volume_identity() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impjoin").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "Astonishing X-Men (1999)").await;
    issue(&conn, existing_thread, "2", 1).await;
    conn.execute(
        "UPDATE threads SET total_issues = 1, issues_remaining = 1, queue_position = 4 \
         WHERE id = $1",
        &[&existing_thread],
    )
    .await
    .unwrap();
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '1234', '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'seed', now(), now())",
        &[&existing_thread, &series_identity],
    )
    .await
    .unwrap();
    let order: i32 = conn
        .query_one(
            "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'Arc') RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_order_items (reading_order_id, thread_id, position) \
         VALUES ($1, $2, 1)",
        &[&order, &existing_thread],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men #1",
                "comicvine_issue_id": 7001,
                "issue_number": "1",
                "comicvine_volume_id": "4050-1234",
                "reading_order_id": order,
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], existing_thread);
    assert_eq!(body["position"], 1, "the joined thread keeps its slot");
    assert_eq!(
        body["total_items"], 1,
        "an existing slot is not double-counted"
    );

    let conn = state.pool.get().await.unwrap();
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the existing series thread is reused");
    let title: String = conn
        .query_one(
            "SELECT title FROM threads WHERE id = $1",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(title, "Astonishing X-Men (1999)");
    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        numbers,
        vec!["1", "2"],
        "natural issue order places #1 first"
    );
    let counters = conn
        .query_one(
            "SELECT total_issues, issues_remaining, next_unread_issue_id FROM threads WHERE id = $1",
            &[&existing_thread],
        )
        .await
        .unwrap();
    assert_eq!(counters.get::<_, Option<i32>>(0), Some(2));
    assert_eq!(counters.get::<_, i32>(1), 2);
    assert_eq!(
        counters.get::<_, Option<i32>>(2),
        Some(body["issue_id"].as_i64().unwrap() as i32)
    );
    let mapped: i64 = conn
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m \
             JOIN issues i ON i.id = m.issue_id \
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, 1);
    let order_items: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_order_items WHERE reading_order_id = $1",
            &[&order],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        order_items, 1,
        "the joined thread is not duplicated in the order"
    );
}

/// #6336: joining a series thread whose issue number is already occupied is a
/// structured conflict that names the existing series, never a bare 409.
#[tokio::test]
async fn import_issue_reports_an_occupied_number_in_a_joined_series_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impjoinconflict").await;
    set_key(false);
    let conn = state.pool.get().await.unwrap();
    let existing_thread = thread(&conn, user_id, "X-Men / Dr. Doom '98 (1998)").await;
    let existing_issue = issue(&conn, existing_thread, "1", 1).await;
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', '26316', '{}'::json, now(), now()) RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'seed', now(), now())",
        &[&existing_thread, &series_identity],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "X-Men / Dr. Doom '98 #1",
                "comicvine_issue_id": 8801,
                "issue_number": "1",
                "comicvine_volume_id": "26316",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "issue_number_conflict");
    assert_eq!(body["detail"]["thread_id"], existing_thread);
    assert_eq!(
        body["detail"]["thread_title"],
        "X-Men / Dr. Doom '98 (1998)"
    );
    assert_eq!(body["detail"]["issue_number"], "1");
    assert_eq!(body["detail"]["existing_issue_id"], existing_issue);
    assert!(body["detail"]["message"]
        .as_str()
        .unwrap()
        .contains("X-Men / Dr. Doom '98 (1998)"));

    let conn = state.pool.get().await.unwrap();
    let issues: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 1, "a rejected join writes nothing");
}

/// #6336: a new thread records the volume mapping so the next issue of the same
/// series joins it rather than creating another thread with the same title.
#[tokio::test]
async fn import_issue_records_the_volume_mapping_for_a_new_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-impvolume").await;
    set_key(false);

    let (status, first) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men",
                "comicvine_issue_id": 7101,
                "issue_number": "1",
                "comicvine_volume_id": "4050-4321",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first:?}");
    let thread_id = first["thread_id"].as_i64().unwrap() as i32;

    let conn = state.pool.get().await.unwrap();
    let mapped: String = conn
        .query_one(
            "SELECT e.external_id FROM thread_external_series_mappings m \
             JOIN external_identities e ON e.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(mapped, "4321", "the mapping stores the bare volume id");
    drop(conn);

    let (status, second) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men",
                "comicvine_issue_id": 7102,
                "issue_number": "2",
                "comicvine_volume_id": "4321",
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second:?}");
    assert_eq!(second["thread_id"], thread_id);
    let conn = state.pool.get().await.unwrap();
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
