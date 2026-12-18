use super::*;

#[tokio::test]
async fn black_hammer_authored_order_beats_partially_covered_natural_positions() {
    let (state, token, csrf, user_id, _guard) = setup_user("tord-bh").await;
    let conn = state.pool.get().await.unwrap();
    let black_hammer = thread(&conn, user_id, "Black Hammer (2016)").await;
    let other = thread(&conn, user_id, "Interleaved title").await;
    let twelve = issue(&conn, black_hammer, "12", 1, "unread").await;
    let unlisted = issue(&conn, black_hammer, "12.5", 2, "unread").await;
    let thirteen = issue(&conn, black_hammer, "13", 3, "unread").await;
    let read_gap = issue(&conn, other, "1", 1, "read").await;
    frontier(&conn, black_hammer, twelve).await;
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
             VALUES ($1, 'Black Hammer authored order', 'strict', NOW(), NOW()) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    // The template suggests loose; the personal list explicitly chooses strict.
    conn.execute(
        "WITH template AS (
            INSERT INTO global_cbl_definitions
              (definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id)
            VALUES ('black-hammer:loose', 'Black Hammer source', 'loose', $1, $2)
            RETURNING id
         )
         INSERT INTO global_cbl_definition_adoptions (definition_id, user_id, custom_cbl_list_id, adopted_at)
         SELECT id, $1, $2, NOW() FROM template",
        &[&user_id, &list_id],
    ).await.unwrap();
    conn.execute(
        "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
         SELECT $1, issue_id, (ord - 1)::int, NOW()
         FROM unnest($2::int[]) WITH ORDINALITY AS u(issue_id, ord)",
        &[&list_id, &vec![thirteen, read_gap, twelve]],
    )
    .await
    .unwrap();

    let (status, graph) = send(&state, get("/api/v2/reading-graph", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{graph:?}");
    assert_eq!(graph["status"], "ok", "{graph:?}");

    let (status, queue) = send(&state, get("/api/v2/threads?page_size=100", &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{queue:?}");
    let row = queue["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(black_hammer))
        .unwrap();
    assert_eq!(row["next_unread_issue_number"], "13", "{row:?}");
    assert_eq!(row["is_blocked"], false, "{row:?}");

    let detail_path = format!("/api/v2/threads/{black_hammer}");
    let (status, detail) = send(&state, get(&detail_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{detail:?}");
    assert_eq!(
        detail["next_unread_issue_id"],
        json!(thirteen),
        "{detail:?}"
    );

    assert_eq!(detail["next_unread_issue_number"], "13");
    let reader_path = format!("/api/v2/reading-lists/{list_id}/reader");
    let (status, reader) = send(&state, get(&reader_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{reader:?}");
    let entries = reader["entries"].as_array().unwrap();
    assert_eq!(entries[0]["issue_id"], json!(thirteen));
    assert_eq!(entries[0]["availability"], "available", "{reader:?}");
    assert_eq!(entries[1]["issue_id"], json!(read_gap));
    assert_eq!(entries[1]["availability"], "read", "{reader:?}");
    assert_eq!(entries[2]["issue_id"], json!(twelve));
    assert_ne!(entries[2]["availability"], "available", "{reader:?}");

    // The boundary explanation consumes the same authored frontier; it must
    // not re-introduce a natural-first #12 while #13 is the strict frontier.
    let boundary_path = "/api/v2/reading-boundaries";
    let boundary_key = black_hammer.to_string();
    let (status, boundary) = send(
        &state,
        post(
            boundary_path,
            &token,
            &csrf,
            Some(json!({"thread_ids": [black_hammer]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{boundary:?}");
    let explanation = &boundary["threads"][&boundary_key];
    assert_eq!(explanation["state"], "available", "{boundary:?}");
    assert_eq!(
        explanation["next"]["issue"]["issue_id"],
        json!(thirteen),
        "{boundary:?}"
    );

    // The authored reverse is valid, but an explicit contradiction is not.
    let (status, rejected) = send(
        &state,
        post(
            "/api/v2/dependencies/",
            &token,
            &csrf,
            Some(json!({
                "source_type": "issue", "source_id": twelve,
                "target_type": "issue", "target_id": thirteen,
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected:?}");
    assert!(rejected["detail"]
        .as_str()
        .unwrap()
        .contains("Nothing was changed"));
    assert!(!conn.query_one(
        "SELECT EXISTS(SELECT 1 FROM dependencies WHERE source_issue_id = $1 AND target_issue_id = $2)",
        &[&twelve, &thirteen],
    ).await.unwrap().get::<_, bool>(0));
    let persisted = conn
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id = $1 ORDER BY position, id",
            &[&list_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, i32>(0))
        .collect::<Vec<_>>();
    assert_eq!(persisted, vec![thirteen, read_gap, twelve]);

    let roll_path = "/api/v2/roll/eligible-issue-ids";
    conn.execute(
        "UPDATE issues SET on_sale_date = DATE '2099-01-01' WHERE id = $1",
        &[&thirteen],
    )
    .await
    .unwrap();
    let (status, gated) = send(&state, get(roll_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{gated:?}");
    assert_eq!(gated["issue_ids"], json!([]), "{gated:?}");
    let (status, future_detail) = send(&state, get(&detail_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(future_detail["next_unread_issue_id"], json!(thirteen));
    assert_eq!(future_detail["is_blocked"], true);
    let (status, future_boundary) = send(
        &state,
        post(
            boundary_path,
            &token,
            &csrf,
            Some(json!({"thread_ids": [black_hammer]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{future_boundary:?}");
    let future_explanation = &future_boundary["threads"][&boundary_key];
    assert_eq!(
        future_explanation["state"], "blocked",
        "{future_boundary:?}"
    );
    assert_eq!(
        future_explanation["next"]["issue"]["issue_id"],
        json!(thirteen),
        "a future release must not substitute #12 for the strict frontier: {future_boundary:?}"
    );
    conn.execute(
        "UPDATE issues SET on_sale_date = NULL WHERE id = $1",
        &[&thirteen],
    )
    .await
    .unwrap();

    let prerequisite = thread(&conn, user_id, "Independent prerequisite").await;
    let blocker = issue(&conn, prerequisite, "1", 1, "unread").await;
    frontier(&conn, prerequisite, blocker).await;
    dependency(&conn, blocker, thirteen, None).await;
    let (status, pending) = send(&state, get(roll_path, &token, &csrf)).await;
    assert_eq!(status, StatusCode::OK, "{pending:?}");
    assert_eq!(pending["issue_ids"], json!([blocker]), "{pending:?}");
    let (status, blocked) = send(
        &state,
        get(&format!("{detail_path}/eligibility"), &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{blocked:?}");
    assert_eq!(
        blocked["blocking_dependencies"][0]["issue_id"],
        json!(blocker),
        "{blocked:?}"
    );
    conn.execute(
        "UPDATE issues SET status = 'read' WHERE id = $1",
        &[&blocker],
    )
    .await
    .unwrap();

    for expected in [thirteen, twelve, unlisted] {
        let (status, roll) = send(&state, get(roll_path, &token, &csrf)).await;
        assert_eq!(status, StatusCode::OK, "{roll:?}");
        assert_eq!(roll["graph_status"], "ok", "{roll:?}");
        assert_eq!(roll["issue_ids"], json!([expected]), "{roll:?}");
        let (status, boundary) = send(
            &state,
            post(
                boundary_path,
                &token,
                &csrf,
                Some(json!({"thread_ids": [black_hammer]})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{boundary:?}");
        assert_eq!(
            boundary["threads"][&boundary_key]["next"]["issue"]["issue_id"],
            json!(expected),
            "Roll and the boundary must agree: {boundary:?}"
        );
        if expected != unlisted {
            conn.execute(
                "UPDATE issues SET status = 'read' WHERE id = $1",
                &[&expected],
            )
            .await
            .unwrap();
        }
    }
}
