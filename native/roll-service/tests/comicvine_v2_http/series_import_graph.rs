use super::*;
use super::comicvine_v2_support::{set_key, setup_user};

#[tokio::test]
async fn series_import_rolls_back_when_marking_an_excluded_issue_read_would_restore_a_cycle() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-series-cycle").await;
    set_key(true);
    let (issue_ten, issue_two) = {
        let conn = state.pool.get().await.unwrap();
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
                 status, user_id) VALUES ('Reused', 2, 2, 1, 'active', $1) RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let issue_ten: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
                 VALUES ($1, '10', 1, 'unread', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        let issue_two: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
                 VALUES ($1, '2', 2, 'unread', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .unwrap()
            .get(0);
        let identity: i32 = conn
            .query_one(
                "INSERT INTO external_identities \
                    (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ('comicvine', 'series', '71', '{}'::json, NOW(), NOW()) RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO thread_external_series_mappings \
                (thread_id, external_identity_id, status, evidence_source, confidence, \
                 created_at, updated_at) \
             VALUES ($1, $2, 'confirmed', 'test', 1.0, NOW(), NOW())",
            &[&thread_id, &identity],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO collection_exclusions (user_id, issue_id, created_at)
             VALUES ($1, $2, NOW())",
            &[&user_id, &issue_ten],
        )
        .await
        .unwrap();
        (issue_ten, issue_two)
    };
    // While #10 is unread and excluded, contraction removes the 10 -> 2 -> 10 loop.
    let (status, list) = send(
        &state,
        call(
            "POST",
            "/api/v2/reading-lists",
            &token,
            &csrf,
            Some(json!({
                "name": "Cycle order", "mode": "loose",
                "issue_ids": [issue_two, issue_ten],
                "entry_intents": {(issue_ten.to_string()): {"gate": "after_previous"}},
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list:?}");
    let list_id = list["id"].as_i64().unwrap() as i32;
    let (status, graph) = send(&state, get("/api/v2/reading-graph", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "ok", "{graph:?}");

    let snapshot = "SELECT jsonb_build_array(
        (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
        (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i),
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM external_identities e),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM thread_external_series_mappings m),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM issue_external_identity_mappings m),
        (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
        (SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM collection_exclusions x),
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e)
    )::text";
    let before: String = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(snapshot, &[])
        .await
        .unwrap()
        .get(0);

    // A new #1 is appended because the saved order is nonnumeric. The
    // requested read prefix therefore marks #10 read and restores its edges.
    provider_ok(&state, json!({"results": {"id": 71, "name": "Collision"}}));
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
            roster_row(7101, "10", 71),
            roster_row(7102, "2", 71),
            roster_row(7103, "1", 71),
        ]}),
    );
    let (status, refused) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 71, "already_read_count": 1})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused:?}");
    let detail = refused["detail"].as_str().unwrap();
    assert!(detail.contains("Cycle order"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");

    let after: String = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(snapshot, &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before, "a refused import must roll back as one unit");
    let (status, graph) = send(&state, get("/api/v2/reading-graph", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "ok", "{graph:?}");
    let entries: i64 = state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1 AND issue_id = ANY($2)",
            &[&list_id, &vec![issue_ten, issue_two]],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entries, 2);
}

#[tokio::test]
async fn series_import_guard_rejects_reseating_a_reused_thread_into_a_cycle() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-series-cycle").await;
    set_key(true);
    let prerequisite_id: i32 = {
        let conn = state.pool.get().await.unwrap();
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, issues_remaining, total_issues, queue_position, \
                 status, user_id) VALUES ('Reused', 2, 2, 1, 'active', $1) RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        let issues = conn
            .query(
                "WITH inserted AS (INSERT INTO issues
                    (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, '2', 1, 'unread', NOW()), ($1, '10', 2, 'unread', NOW())
                 RETURNING id, position)
                 SELECT id FROM inserted ORDER BY position",
                &[&thread_id],
            )
            .await
            .unwrap();
        let issue_two: i32 = issues[0].get(0);
        let issue_ten: i32 = issues[1].get(0);
        conn.execute(
            "INSERT INTO collection_exclusions (user_id, issue_id, created_at)
             VALUES ($1, $2, NOW())",
            &[&user_id, &issue_two],
        )
        .await
        .unwrap();
        let identity: i32 = conn
            .query_one(
                "INSERT INTO external_identities \
                    (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ('comicvine', 'series', '873350', '{}'::json, NOW(), NOW()) RETURNING id",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO thread_external_series_mappings \
                (thread_id, external_identity_id, status, evidence_source, confidence, \
                 created_at, updated_at) \
             VALUES ($1, $2, 'confirmed', 'test', 1.0, NOW(), NOW())",
            &[&thread_id, &identity],
        )
        .await
        .unwrap();
        // #2 is excluded while unread, so the 2 -> 10 -> 2 loop is contracted out.
        conn.query_one(
            "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin)
             VALUES (NOW(), $1, $2, 'reader') RETURNING id",
            &[&issue_ten, &issue_two],
        )
        .await
        .unwrap()
        .get(0)
    };
    let (status, graph) = send(&state, get("/api/v2/reading-graph", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "ok", "{graph:?}");

    // Global identities are limited to this fixture's provider keys.
    let snapshot = async || -> String {
        let sql = "SELECT jsonb_build_array(
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY e.id) FROM external_identities e
           WHERE e.provider = 'comicvine' AND (e.entity_type, e.external_id) IN
             (('series', '873350'), ('issue', '8733501'), ('issue', '8733502'), ('issue', '8733503'))),
        (SELECT jsonb_agg(to_jsonb(t) ORDER BY t.id) FROM threads t WHERE t.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(i) ORDER BY i.id) FROM issues i
           JOIN threads t ON t.id = i.thread_id WHERE t.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY m.id) FROM thread_external_series_mappings m
           JOIN threads t ON t.id = m.thread_id WHERE t.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY m.id) FROM issue_external_identity_mappings m
           JOIN issues i ON i.id = m.issue_id JOIN threads t ON t.id = i.thread_id
           WHERE t.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(l) ORDER BY l.id) FROM custom_cbl_lists l WHERE l.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(e) ORDER BY e.id) FROM custom_cbl_entries e
           JOIN custom_cbl_lists l ON l.id = e.list_id WHERE l.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(x) ORDER BY x.id) FROM collection_exclusions x
           WHERE x.user_id = $1),
        (SELECT jsonb_agg(to_jsonb(d) ORDER BY d.id) FROM dependencies d
           JOIN issues i ON i.id = d.source_issue_id JOIN threads t ON t.id = i.thread_id
           WHERE t.user_id = $1)
    )::text";
        state
            .pool
            .get()
            .await
            .unwrap()
            .query_one(sql, &[&user_id])
            .await
            .unwrap()
            .get(0)
    };
    let before = snapshot().await;

    // The import seats #1 ahead of #2 and #10. Marking the first two read
    // restores #2's edges; the explicit 10 -> 2 now conflicts with 2 -> 10.
    let volume = json!({"results": {"id": 873350, "name": "Collision"}});
    provider_ok(&state, volume);
    provider_ok(
        &state,
        json!({"number_of_total_results": 3, "results": [
            roster_row(8733501, "10", 873350),
            roster_row(8733502, "2", 873350),
            roster_row(8733503, "1", 873350),
        ]}),
    );
    let (status, refused) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/series:import",
            &token,
            &csrf,
            Some(json!({"comicvine_volume_id": 873350, "already_read_count": 2})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused:?}");
    let detail = refused["detail"].as_str().unwrap();
    assert!(
        detail.contains(&format!("prerequisite {prerequisite_id}")),
        "{detail}"
    );
    assert!(detail.contains("Nothing was changed"), "{detail}");

    assert_eq!(snapshot().await, before, "refused import must roll back");
    let (status, graph) = send(&state, get("/api/v2/reading-graph", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "ok", "{graph:?}");
}
