use super::*;

async fn snapshot(conn: &Conn) -> String {
    conn.query_one(
        "SELECT jsonb_build_array(
           (SELECT jsonb_agg(to_jsonb(t) ORDER BY id) FROM threads t),
           (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM issues i),
           (SELECT jsonb_agg(to_jsonb(l) ORDER BY id) FROM custom_cbl_lists l),
           (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM custom_cbl_entries e),
           (SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM collection_exclusions x),
           (SELECT jsonb_agg(to_jsonb(e) ORDER BY id) FROM events e)
         )::text",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

#[tokio::test]
async fn conversion_of_existing_issues_cannot_restore_a_cycle_through_an_exclusion() {
    let (state, token, csrf, user, _guard) = setup_user("migration-graph").await;
    let conn = state.pool.get().await.unwrap();
    let thread = plain_thread(&conn, user, "Legacy series", 2, 1).await;
    let ten = issue(&conn, thread, "10", 1, "unread").await;
    let two = issue(&conn, thread, "2", 2, "unread").await;
    conn.execute(
        "INSERT INTO collection_exclusions (user_id, issue_id, created_at)
         VALUES ($1, $2, NOW())",
        &[&user, &ten],
    )
    .await
    .unwrap();

    // The natural 10 -> 2 edge and explicit 2 -> 10 gate only form a
    // cycle after #10 is marked read and no longer contracted out.
    let (status, list) = send(
        &state,
        post(
            "/api/v2/reading-lists",
            &token,
            &csrf,
            Some(json!({
                "name": "Explicit legacy order",
                "mode": "loose",
                "issue_ids": [two, ten],
                "entry_intents": {(ten.to_string()): {"gate": "after_previous"}},
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{list}");
    let list_id = list["id"].as_i64().unwrap();
    let graph_path = "/api/v2/reading-graph";
    let (status, graph) = send(&state, authed("GET", graph_path, &token, &csrf, None)).await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "ok", "{graph}");

    let before = snapshot(&conn).await;
    let path = format!("/api/v1/threads/{thread}:migrateToIssuesSimple");
    let (status, refused) = send(
        &state,
        post(&path, &token, &csrf, Some(json!({"issue_number": "2"}))),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    let detail = refused["detail"].as_str().unwrap();
    assert!(detail.contains("Explicit legacy order"), "{detail}");
    assert!(detail.contains("Legacy series #10"), "{detail}");
    assert!(detail.contains("Legacy series #2"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");
    assert_eq!(snapshot(&conn).await, before);

    let list_path = format!("/api/v2/reading-lists/{list_id}");
    let (status, deleted) = send(&state, authed("DELETE", &list_path, &token, &csrf, None)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{deleted}");
    let (status, converted) = send(
        &state,
        post(&path, &token, &csrf, Some(json!({"issue_number": "2"}))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{converted}");
    assert_eq!(converted["total_issues"], 2);
    assert_eq!(converted["next_unread_issue_id"], two);
    let issues = positions(&conn, thread).await;
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0], ("10".to_owned(), 1, "read".to_owned()));
    assert_eq!(issues[1], ("2".to_owned(), 2, "unread".to_owned()));
    let exclusions: i64 = conn
        .query_one(
            "SELECT count(*) FROM collection_exclusions WHERE user_id = $1 AND issue_id = $2",
            &[&user, &ten],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(exclusions, 1);

    let (status, graph) = send(&state, authed("GET", graph_path, &token, &csrf, None)).await;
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
    assert_eq!(roll["issue_ids"], json!([two]), "{roll}");
}
