use super::*;

async fn saved_state(conn: &Conn) -> String {
    conn.query_one(
        "SELECT jsonb_build_array(
           (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
           (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i),
           (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
           (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
           (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e),
           (SELECT jsonb_agg(to_jsonb(o) ORDER BY id) FROM issue_read_operations o)
         )::text",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn position_move_checks_the_same_explicit_order_as_full_reorder() {
    let (state, token, csrf, user, _guard) = setup_user("issue-position-graph").await;
    let conn = state.pool.get().await.unwrap();
    let (thread, ids) = series(
        &conn,
        user,
        "Reversed series",
        1,
        "active",
        &[("2", "unread"), ("9", "unread"), ("10", "unread")],
    )
    .await;
    let (two, nine, ten) = (ids[0], ids[1], ids[2]);
    let (status, list) = send(
        &state,
        authed(
            "POST",
            "/api/v2/reading-lists",
            &token,
            &csrf,
            Some(json!({
                "name": "Authored reverse",
                "mode": "strict",
                "issue_ids": [nine, two],
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");

    // Keeping the same stored positions is not an explicit revision of the order.
    let (status, noop) = send(
        &state,
        move_req(
            &format!("/api/v2/issues/{two}/position"),
            &token,
            &csrf,
            Some(json!({"after_issue_id": null})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{noop}");
    assert_eq!(positions(&conn, thread).await, ids);

    let before = saved_state(&conn).await;
    let move_path = format!("/api/v2/issues/{nine}/position");
    let (status, single) = send(
        &state,
        move_req(
            &move_path,
            &token,
            &csrf,
            Some(json!({"after_issue_id": ten})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{single}");
    let detail = single["detail"].as_str().unwrap();
    assert!(detail.contains("Authored reverse"), "{detail}");
    assert!(detail.contains("Reversed series #2"), "{detail}");
    assert!(detail.contains("Reversed series #9"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");
    assert_eq!(saved_state(&conn).await, before);

    let order_path = format!("/api/v2/threads/{thread}/issue-order");
    let (status, bulk) = send(
        &state,
        authed(
            "PUT",
            &order_path,
            &token,
            &csrf,
            Some(json!({"issue_ids": [two, ten, nine]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{bulk}");
    assert_eq!(single, bulk);
    assert_eq!(saved_state(&conn).await, before);

    // A move that agrees with the nonnumeric authored order is accepted.
    let (status, aligned) = send(
        &state,
        move_req(
            &move_path,
            &token,
            &csrf,
            Some(json!({"after_issue_id": null})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{aligned}");
    assert_eq!(positions(&conn, thread).await, vec![nine, two, ten]);
    assert_eq!(thread_row(&conn, thread).await.next, Some(nine));

    let (status, graph) = send(
        &state,
        authed("GET", "/api/v2/reading-graph", &token, &csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "ok", "{graph}");

    let (status, roll) = send(
        &state,
        authed(
            "GET",
            "/api/v2/roll/eligible-issue-ids",
            &token,
            &csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{roll}");
    assert_eq!(roll["issue_ids"], json!([nine]), "{roll}");
}
