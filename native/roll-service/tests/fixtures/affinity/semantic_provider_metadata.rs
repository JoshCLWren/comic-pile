// #7168: character, team and story-arc provider metadata participates in
// the affinity model on both rated history and the exact target. Rated
// rows carry empty canonical arrays beside populated provider-shaped
// `*_credits` arrays (the Wolverine #65 production shape); the target
// carries canonical arrays, a duplicate provider-shaped entry for the
// same stable id, and a name-only entry that must never become a feature.

use super::*;

fn semantic_ref(id: i64, name: &str) -> Value {
    json!({"id": id, "name": name})
}

fn history_metadata() -> Value {
    json!({
        "creator_credits": [],
        "characters": [],
        "character_credits": [semantic_ref(1, "Wolverine"), semantic_ref(2, "Cyclops")],
        "teams": [],
        "team_credits": [semantic_ref(20, "X-Men")],
        "story_arcs": [],
        "story_arc_credits": [semantic_ref(30, "Weapon X")],
    })
}

fn target_metadata() -> Value {
    json!({
        "creator_credits": [],
        "characters": [semantic_ref(1, "Wolverine"), {"id": "3", "name": "Storm"}],
        "character_credits": [
            semantic_ref(1, "Wolverine (provider shape)"),
            {"name": "Name Only Hero"},
        ],
        "teams": [semantic_ref(20, "X-Men")],
        "team_credits": [],
        "story_arcs": [],
        "story_arc_credits": [semantic_ref(30, "Weapon X")],
    })
}

fn contribution_keys(body: &Value) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = body["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["namespace"].as_str().unwrap().to_string(),
                c["stable_id"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    keys.sort();
    keys
}

#[tokio::test]
async fn semantic_provider_metadata_matches_target_and_history() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-semantic").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Wolverine").await;
    for (index, rating) in [5.0, 5.0, 4.0, 4.0].into_iter().enumerate() {
        let id = issue(
            &conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        metadata_identity(
            &conn,
            id,
            &format!("cv-semantic-{user_id}-{index}-{}", unique_suffix()),
            history_metadata(),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let target = issue(&conn, thread_id, "65", 65, "unread").await;
    let target_identity = metadata_identity(
        &conn,
        target,
        &format!("cv-semantic-target-{}", unique_suffix()),
        target_metadata(),
    )
    .await;
    let dup_thread = thread(&conn, user_id, "Wolverine Dup").await;
    let duplicate = issue(&conn, dup_thread, "65", 1, "unread").await;
    map_identity(&conn, duplicate, target_identity).await;
    // Secondary confirmed issue identities are not the elected comic.
    metadata_identity(
        &conn,
        target,
        &format!("cv-secondary-{}", unique_suffix()),
        json!({"characters": [semantic_ref(777, "Other issue")]}),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready");
    approx(body["personal_mean"].as_f64().unwrap(), 4.5);
    assert_eq!(body["matching_evidence_issues"], 4);
    // Wolverine appears in both source arrays but votes once; the
    // name-only entry adds no feature. Target features are therefore
    // character 1/3, team 20 and story_arc 30, of which history knows
    // all but Storm.
    assert_eq!(body["target_feature_count"], 4);
    assert_eq!(body["known_feature_count"], 3);
    assert_eq!(
        contribution_keys(&body),
        vec![
            ("character".to_string(), "1".to_string()),
            ("story_arc".to_string(), "30".to_string()),
            ("team".to_string(), "20".to_string()),
        ]
    );
    let wolverine = body["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["namespace"] == "character" && c["stable_id"] == "1")
        .unwrap();
    assert_eq!(wolverine["display_label"], "Wolverine");
    let sum: f64 = body["contributions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["contribution"].as_f64().unwrap())
        .sum();
    approx(
        body["personal_mean"].as_f64().unwrap() + sum,
        body["estimate"].as_f64().unwrap(),
    );

    // A suppressed duplicate of the target resolves to the canonical
    // issue with the same semantic evidence.
    let (dup_status, dup_body) = get_affinity(&state, &token, &csrf, duplicate).await;
    assert_eq!(dup_status, StatusCode::OK, "{dup_body:?}");
    assert_eq!(dup_body["issue_id"], target);
    assert_eq!(dup_body["target_feature_count"], 4);
    assert_eq!(contribution_keys(&dup_body), contribution_keys(&body));

    // Another reader sees none of this metadata: the target is the same
    // 404 body as a nonexistent issue.
    let other_name = format!("affinity-semf-{}-{}", std::process::id(), unique_suffix());
    let (token2, csrf2, _other) = register_user(&state, &other_name).await;
    let (foreign_status, foreign_body) = get_affinity(&state, &token2, &csrf2, target).await;
    let (missing_status, missing_body) = get_affinity(&state, &token2, &csrf2, i32::MAX).await;
    assert_eq!(foreign_status, StatusCode::NOT_FOUND, "{foreign_body:?}");
    assert_eq!(missing_status, StatusCode::NOT_FOUND, "{missing_body:?}");
    assert_eq!(foreign_body, missing_body);
}

#[tokio::test]
async fn semantic_evidence_uses_only_own_rated_history() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-semantic-b").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Other Series").await;
    for (index, rating) in [5.0, 5.0, 5.0].into_iter().enumerate() {
        let id = issue(
            &conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        metadata_identity(
            &conn,
            id,
            &format!("cv-semantic-b-{user_id}-{index}-{}", unique_suffix()),
            json!({
                "characters": [],
                "character_credits": [semantic_ref(99, "Other Hero")],
            }),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
    }
    let target = issue(&conn, thread_id, "9", 9, "unread").await;
    metadata_identity(
        &conn,
        target,
        &format!("cv-semantic-b-target-{}", unique_suffix()),
        json!({"characters": [semantic_ref(99, "Other Hero"), semantic_ref(1, "Wolverine")]}),
    )
    .await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready");
    // Only this reader's own character evidence counts; Wolverine (id 1)
    // is unknown in this reader's history and contributes nothing.
    assert_eq!(
        contribution_keys(&body),
        vec![("character".to_string(), "99".to_string())]
    );
}
