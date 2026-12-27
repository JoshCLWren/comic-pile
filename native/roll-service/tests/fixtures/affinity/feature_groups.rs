//! #7172: namespace-neutral feature groups and signed evidence through
//! the real affinity router for creator-only, tag-only and mixed issues.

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
        "INSERT INTO tag_assignments_arc(tag_id, created_at, issue_id, thread_id, custom_cbl_list_id) \
         VALUES ($1, NOW(), $2, NULL, NULL)",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
}

async fn get_path(state: &Arc<AppState>, token: &str, csrf: &str, path: &str) -> StatusCode {
    let request = Request::builder()
        .method("GET")
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("x-csrf-token", csrf)
        .header(header::COOKIE, format!("csrf_token={csrf}"))
        .body(Body::empty())
        .unwrap();
    router(state.clone())
        .oneshot(request)
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn creator_only_issue_reports_feature_group_and_evidence() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-grp-creator").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Creator Group").await;
    for (index, rating) in [5.0, 5.0, 4.0].into_iter().enumerate() {
        let id = issue(&conn, thread_id, &format!("{index}"), index as i32, "read").await;
        credit_identity(
            &conn,
            id,
            &format!("cv-grp-creator-{user_id}-{index}-{}", unique_suffix()),
            json!([credit(100, "Writer One", "writer")]),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let unrelated = issue(&conn, thread_id, "4", 4, "read").await;
    rate(&conn, user_id, thread_id, unrelated, 2.0).await;
    let target = issue(&conn, thread_id, "99", 99, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-grp-creator-target-{}", unique_suffix()),
        json!([credit(100, "Writer One", "writer")]),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let groups = body["feature_groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{body:?}");
    assert_eq!(groups[0]["namespace"], "creator:writer");
    assert_eq!(groups[0]["display_label"], "Creator Writer");
    assert_eq!(groups[0]["known_features"], 1);
    assert_eq!(groups[0]["total_features"], 1);
    assert_eq!(groups[0]["coverage"], 1.0);
    let sources = groups[0]["sources"].as_array().unwrap();
    assert!(!sources.is_empty());
    for source in sources {
        assert!(source.as_str().is_some_and(|v| !v.is_empty()));
    }
    let contributions = body["contributions"].as_array().unwrap();
    assert_eq!(contributions.len(), 1);
    assert_eq!(contributions[0]["sample_size"], 3);
    assert_eq!(contributions[0]["shrinkage"], 8.0);
    assert!(contributions[0]["effect"].as_f64().unwrap() > 0.0);
}

#[tokio::test]
async fn tag_only_unmapped_issue_uses_exact_issue_operation_without_creator_keys() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-grp-tag").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Tag Group").await;
    let moody = make_tag(&conn, "moody").await;
    for (index, rating) in [5.0, 5.0, 4.0].into_iter().enumerate() {
        let id = issue(&conn, thread_id, &format!("{index}"), index as i32, "read").await;
        assign_tag(&conn, moody, id).await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let unrelated = issue(&conn, thread_id, "4", 4, "read").await;
    rate(&conn, user_id, thread_id, unrelated, 2.0).await;
    let target = issue(&conn, thread_id, "99", 99, "unread").await;
    assign_tag(&conn, moody, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready", "{body:?}");
    assert_eq!(body["target_feature_count"], 1);
    let groups = body["feature_groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{body:?}");
    assert_eq!(groups[0]["namespace"], "custom");
    assert_eq!(groups[0]["display_label"], "Custom");
    assert_eq!(groups[0]["known_features"], 1);
    assert_eq!(groups[0]["total_features"], 1);
    assert_eq!(groups[0]["coverage"], 1.0);
    assert_eq!(groups[0]["sources"], json!([format!("tag:{moody}")]));
    let contributions = body["contributions"].as_array().unwrap();
    assert_eq!(contributions.len(), 1);
    assert_eq!(contributions[0]["namespace"], "custom");
    assert_eq!(contributions[0]["stable_id"], "tag:moody");
    assert_eq!(contributions[0]["sample_size"], 3);
    assert_eq!(contributions[0]["shrinkage"], 8.0);
    assert!(contributions[0]["contribution"].as_f64().unwrap() > 0.0);
    for coefficient in body["coefficients"].as_array().unwrap() {
        assert_eq!(coefficient["namespace"], "custom");
    }
    for group in groups {
        assert!(!group["namespace"].as_str().unwrap().starts_with("creator"));
    }
    // There is no per-namespace endpoint; the exact-issue operation is the
    // only call.
    let per_namespace = get_path(
        &state,
        &token,
        &csrf,
        &format!("/api/v2/issues/{target}/affinity/custom"),
    )
    .await;
    assert_eq!(per_namespace, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mixed_issue_groups_each_present_namespace() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-grp-mixed").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Mixed Group").await;
    let moody = make_tag(&conn, "moody").await;
    for (index, rating) in [5.0, 5.0, 4.0].into_iter().enumerate() {
        let id = issue(&conn, thread_id, &format!("{index}"), index as i32, "read").await;
        credit_identity(
            &conn,
            id,
            &format!("cv-grp-mixed-{user_id}-{index}-{}", unique_suffix()),
            json!([credit(100, "Writer One", "writer")]),
        )
        .await;
        assign_tag(&conn, moody, id).await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let unrelated = issue(&conn, thread_id, "4", 4, "read").await;
    rate(&conn, user_id, thread_id, unrelated, 2.0).await;
    let target = issue(&conn, thread_id, "99", 99, "unread").await;
    credit_identity(
        &conn,
        target,
        &format!("cv-grp-mixed-target-{}", unique_suffix()),
        json!([credit(100, "Writer One", "writer")]),
    )
    .await;
    assign_tag(&conn, moody, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let groups = body["feature_groups"].as_array().unwrap();
    let namespaces: Vec<&str> = groups
        .iter()
        .map(|g| g["namespace"].as_str().unwrap())
        .collect();
    assert_eq!(namespaces, vec!["creator:writer", "custom"]);
    for group in groups {
        assert_eq!(group["known_features"], 1);
        assert_eq!(group["total_features"], 1);
        assert_eq!(group["coverage"], 1.0);
        assert!(!group["sources"].as_array().unwrap().is_empty());
    }
    assert_eq!(groups[1]["sources"], json!([format!("tag:{moody}")]));
    let contributions = body["contributions"].as_array().unwrap();
    assert_eq!(contributions.len(), 2);
    for contribution in contributions {
        assert_eq!(contribution["sample_size"], 3);
        assert_eq!(contribution["shrinkage"], 8.0);
        assert!(contribution["contribution"].as_f64().unwrap() > 0.0);
    }
}
