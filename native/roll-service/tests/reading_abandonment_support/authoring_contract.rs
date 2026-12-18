use super::*;

fn assert_named_conflict(body: &serde_json::Value) {
    let detail = &body["detail"];
    assert_eq!(detail["code"], "reading_list_cycle", "{body}");
    let path = detail["path"].as_array().unwrap();
    assert_eq!(path.len(), 2, "{body}");
    let requirements = [
        ("Small A #1", "Small B #1", "Small list"),
        ("Small B #1", "Small A #1", "Incoming order"),
    ];
    for (source, target, order) in requirements {
        assert!(
            path.iter().any(|edge| {
                edge["source_issue_name"] == source
                    && edge["target_issue_name"] == target
                    && edge["origin"]
                        .as_str()
                        .is_some_and(|origin| origin.contains(order))
                    && edge["source_thread_id"].is_i64()
                    && edge["target_thread_id"].is_i64()
            }),
            "{body}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mounted_list_create_and_save_share_structured_cycle_rejection() {
    let ctx = setup("structured-order").await;
    let fx = seed_small(&ctx).await;
    let write =
        json!({"name":"Incoming order","mode":"strict","issue_ids":[fx.issue_b,fx.issue_a]});
    let new = "/api/v2/reading-lists";
    let (status, refused) = send(
        &ctx.state,
        authed("POST", new, &ctx.token, &ctx.csrf, Some(write.clone())),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert_named_conflict(&refused);
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_lists WHERE user_id=$1",
            &[&ctx.user_id]
        )
        .await,
        1
    );
    let incoming = insert_list(&ctx, ctx.user_id, "Incoming order", "loose").await;
    insert_entry(&ctx, incoming, fx.issue_b, 1, false, "none").await;
    insert_entry(&ctx, incoming, fx.issue_a, 2, false, "none").await;
    let path = format!("{new}/{incoming}");
    let (status, before) = send(
        &ctx.state,
        authed("GET", &path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{before}");
    let entries = source_entry_rows(&ctx, incoming).await;
    let history = issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b]).await;
    let mut write = write;
    write["expected_updated_at"] = before["updated_at"].clone();
    let (status, refused) = send(
        &ctx.state,
        authed("PUT", &path, &ctx.token, &ctx.csrf, Some(write)),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
    assert_named_conflict(&refused);
    let (status, after) = send(
        &ctx.state,
        authed("GET", &path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after, before);
    assert_eq!(source_entry_rows(&ctx, incoming).await, entries);
    assert_eq!(
        issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b]).await,
        history
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_non_numeric_reverse_order_saves_without_confirmation() {
    let ctx = setup("nonnumeric-order").await;
    let alpha = insert_thread(&ctx, ctx.user_id, "Alpha", "active", 1).await;
    let beta = insert_thread(&ctx, ctx.user_id, "Beta", "active", 2).await;
    let conn = ctx.state.pool.get().await.unwrap();
    let special: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, 'Special', 1, 'unread', NOW()) RETURNING id",
            &[&alpha],
        )
        .await
        .unwrap()
        .get(0);
    let annual: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, 'Annual', 1, 'unread', NOW()) RETURNING id",
            &[&beta],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);
    // Reverse of the threads' queue order with non-numeric labels: ordinary
    // valid authoring must not require cycle confirmation.
    let (status, created) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-lists",
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "name": "Nonnumeric reverse",
                "mode": "strict",
                "issue_ids": [special, annual],
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let list_id = created["id"].as_i64().unwrap() as i32;
    let order: Vec<i32> = source_entry_rows(&ctx, list_id)
        .await
        .into_iter()
        .map(|(_, issue_id, _, _, _)| issue_id)
        .collect();
    assert_eq!(order, vec![special, annual]);
    let (status, graph) = send(
        &ctx.state,
        authed("GET", "/api/v2/reading-graph", &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "ok", "{graph}");
}
