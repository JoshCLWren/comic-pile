use super::*;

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

/// Series import retry into an existing reading order: the import must move the
/// existing entry instead of adding a second one, keeping one row per thread
/// and reporting the real count (not a duplicated entry that Python would add).
#[tokio::test]
async fn series_import_retry_into_a_reading_order_does_not_overcount_items() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-retrycount").await;
    set_key(true);
    let order: i32 = {
        let conn = state.pool.get().await.unwrap();
        let order: i32 = conn
            .query_one(
                "INSERT INTO reading_orders (user_id, name) VALUES ($1, 'O') RETURNING id",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        for n in 0..2 {
            let t = thread(&conn, user_id, &format!("T{n}")).await;
            conn.execute(
                "INSERT INTO reading_order_items (reading_order_id, thread_id, position) VALUES ($1, $2, $3)",
                &[&order, &t, &(n + 1)],
            )
            .await
            .unwrap();
        }
        order
    };
    let mut totals = Vec::new();
    // Initial import plus one retry: the retry must move the entry into the
    // reading order, not add it again. The count is the scenario shape, not
    // a wait bound.
    const IMPORT_PLUS_RETRY: usize = 2;
    for _ in 0..IMPORT_PLUS_RETRY {
        provider_ok(&state, json!({"results": {"id": 1, "name": "Two"}}));
        provider_ok(
            &state,
            json!({"number_of_total_results": 2, "results": [roster_row(11, "1", 1), roster_row(12, "2", 1)]}),
        );
        let (status, body) = send(
            &state,
            call(
                "POST",
                "/api/v2/comicvine/series:import",
                &token,
                &csrf,
                Some(json!({"comicvine_volume_id": 1, "reading_order_id": order})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body:?}");
        totals.push(body["total_items"].as_i64().unwrap());
    }
    assert_eq!(totals, vec![3, 3], "retry moves the entry; it adds none");
}
