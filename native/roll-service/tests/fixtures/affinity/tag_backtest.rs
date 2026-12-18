//! #7171: tag-driven history through the real affinity router (DB-backed).

use super::*;

async fn make_tag(conn: &Conn, name: &str) -> i32 {
    conn.query_one(
        "INSERT INTO tags(name, normalized_name, scope, color, created_at, updated_at) \
         VALUES ($1::text, lower($1::text), 'global', '#225588', NOW(), NOW()) RETURNING id",
        &[&name],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assign_tag(conn: &Conn, tag_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments(tag_id, target_type, target_id, created_at) \
         VALUES ($1, 'Issue', $2, NOW())",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
}

/// #7171: a tag-driven reader reaches a completed paired backtest and the
/// target prediction is served by the tag family, not forced through
/// creator evidence it does not have.
#[tokio::test]
async fn tag_driven_history_completes_backtest_and_predicts_from_tags() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-tag-backtest").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Tag Backtest").await;
    let moody = make_tag(&conn, "moody").await;
    for index in 0..20i64 {
        let id = issue(
            &conn,
            thread_id,
            &format!("{index}"),
            index as i32,
            if index % 3 == 0 { "unread" } else { "read" },
        )
        .await;
        credit_identity(
            &conn,
            id,
            &format!("cv-tagbt-{user_id}-{index}-{}", unique_suffix()),
            json!([credit(100, "Writer One", "writer")]),
        )
        .await;
        rate(
            &conn,
            user_id,
            thread_id,
            id,
            if index % 2 == 0 { 5.0 } else { 1.0 },
        )
        .await;
        if index % 2 == 0 {
            assign_tag(&conn, moody, id).await;
        }
    }
    // Spread rate timestamps so the chronological split has three folds.
    conn.execute(
        "UPDATE events SET timestamp = timestamp + (issue_id % 20) * interval '1 hour' \
         WHERE user_id = $1 AND type = 'rate'",
        &[&user_id],
    )
    .await
    .unwrap();
    let target = issue(&conn, thread_id, "99", 99, "unread").await;
    assign_tag(&conn, moody, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["backtest"]["status"], "completed", "{body:?}");
    assert!(body["backtest"]["validation_mae"].is_number(), "{body:?}");
    assert!(body["backtest"]["test_mae"].is_number(), "{body:?}");
    assert!(
        body["backtest"]["validation_coverage"].as_f64().unwrap() > 0.0,
        "{body:?}"
    );
    assert_eq!(body["status"], "ready", "{body:?}");
    // The tag is the only target feature and it is positively associated.
    assert!(
        body["estimate"].as_f64().unwrap() > body["personal_mean"].as_f64().unwrap(),
        "{body:?}"
    );
    assert!(
        body["contributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["namespace"] == "custom"),
        "{body:?}"
    );
    assert!(
        !body["model"].as_str().unwrap().starts_with("creator"),
        "{body:?}"
    );
    // Verify the new per-family DTO fields are present and correctly structured
    // (#7171: paired family comparison metrics)
    assert!(body["backtest"]["retrospective"].is_object(), "{body:?}");
    assert!(body["backtest"]["as_of_rating"].is_object(), "{body:?}");
    assert!(
        body["backtest"]["series_grouped_families"].is_object(),
        "{body:?}"
    );
    assert!(body["backtest"]["confounding"].is_object(), "{body:?}");
    // The tag-only model should be selected for this tag-driven scenario
    let model_str = body["model"].as_str().unwrap();
    assert!(
        model_str.contains("tag"),
        "tag-driven scenario should select a tag-only model, got {model_str}"
    );
    // The backtest model should also be tag-related
    let backtest_model = body["backtest"]["model"].as_str().unwrap();
    assert!(
        backtest_model.contains("tag"),
        "tag-driven backtest should use tag model, got {backtest_model}"
    );
}
