//! #7170: tag category policy and proven-identity dedupe through the
//! real affinity router (DB-backed).

use super::*;

async fn make_tag(conn: &Conn, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    conn.query_one(
        "INSERT INTO tags(name,normalized_name,scope,owner_user_id,color,created_at,updated_at) \
         VALUES ($1::text,lower($1::text),$2,$3,'#225588',NOW(),NOW()) RETURNING id",
        &[&name, &scope, &owner],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assign_tag(conn: &Conn, tag_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments(tag_id,target_type,target_id,created_at) \
         VALUES ($1,'Issue',$2,NOW())",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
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

/// #7170: proven tag identities dedupe against provider features (no
/// double vote), administrative tags are excluded, and unprefixed
/// custom tags participate.
#[tokio::test]
async fn tag_policy_dedupes_proven_identities_and_excludes_administrative() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-tag-policy").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Tags").await;
    let mut rated_ids = Vec::new();
    for (index, rating) in [5.0, 5.0, 4.0].into_iter().enumerate() {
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
            &format!("cv-tags-{user_id}-{index}-{}", unique_suffix()),
            json!({
                "creator_credits": [credit(100, "Writer One", "writer")],
                "characters": [{"id": 9001, "name": "Wolverine"}],
                "character_credits": [{"id": 9001, "name": "Logan"}],
            }),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
        rated_ids.push(id);
    }
    let target = issue(&conn, thread_id, "9", 9, "unread").await;
    metadata_identity(
        &conn,
        target,
        &format!("cv-tags-target-{}", unique_suffix()),
        json!({
            "creator_credits": [credit(100, "Writer One", "writer")],
            "characters": [{"id": 9001, "name": "Wolverine"}],
            "raw_provider_payload": {"character_credits": [{"id": 9001, "name": "Logan"}]},
        }),
    )
    .await;
    // The alternate-name variant keeps "Wolverine" in `characters` and
    // "Logan" in `character_credits`, but the typed ComicVine tables
    // store one canonical name per entity (the normalize rule keeps
    // the lexicographically first name, here "Logan"), so the proven
    // tag that dedupes against the typed character feature must be
    // named after that canonical name.
    let character_tag = make_tag(&conn, "character:logan", "global", None).await;
    let creator_tag = make_tag(&conn, "creator:writer:writer one", "global", None).await;
    let physical_tag = make_tag(&conn, "physical:floppy", "global", None).await;
    let moody_tag = make_tag(&conn, "moody", "global", None).await;
    // Bare operational labels are Roll bookkeeping, not taste: excluded
    // even though they are colonless and would otherwise be custom.
    let physical_comics_tag = make_tag(&conn, "physical comics", "private", Some(user_id)).await;
    let unreleased_comics_tag = make_tag(&conn, "unreleased comics", "global", None).await;
    for id in &rated_ids {
        assign_tag(&conn, character_tag, *id).await;
        assign_tag(&conn, physical_tag, *id).await;
        assign_tag(&conn, moody_tag, *id).await;
        assign_tag(&conn, physical_comics_tag, *id).await;
        assign_tag(&conn, unreleased_comics_tag, *id).await;
    }
    assign_tag(&conn, character_tag, target).await;
    assign_tag(&conn, creator_tag, target).await;
    assign_tag(&conn, physical_tag, target).await;
    assign_tag(&conn, moody_tag, target).await;
    assign_tag(&conn, physical_comics_tag, target).await;
    assign_tag(&conn, unreleased_comics_tag, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready", "{body:?}");
    // Writer (credit + proven creator tag), character (metadata + proven
    // tag) and custom moody (tag only): three features, physical excluded.
    assert_eq!(body["target_feature_count"], 3, "{body:?}");
    assert_eq!(
        contribution_keys(&body),
        vec![
            ("character".to_string(), "9001".to_string()),
            ("creator:writer".to_string(), "100".to_string()),
            ("custom".to_string(), "tag:moody".to_string()),
        ]
    );
}

/// #7170: ambiguous same-name provider ids never merge with the tag; the
/// tag keeps its own identity, and a tag-only unmapped owned target
/// still reaches a prediction through its custom tag.
#[tokio::test]
async fn ambiguous_tag_names_stay_distinct_and_tag_only_target_predicts() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-tag-ambig").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Ambig").await;
    let mut rated_ids = Vec::new();
    for (index, rating) in [5.0, 4.0, 5.0].into_iter().enumerate() {
        let id = issue(
            &conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        // Two distinct provider ids share the display name "Wolverine".
        let character_id = 9001 + (index % 2) as i64;
        metadata_identity(
            &conn,
            id,
            &format!("cv-ambig-{user_id}-{index}-{}", unique_suffix()),
            json!({
                "creator_credits": [credit(100, "Writer One", "writer")],
                "characters": [{"id": character_id, "name": "Wolverine"}],
            }),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
        rated_ids.push(id);
    }
    let target = issue(&conn, thread_id, "9", 9, "unread").await;
    let character_tag = make_tag(&conn, "character:wolverine", "global", None).await;
    let moody_tag = make_tag(&conn, "moody", "global", None).await;
    for id in &rated_ids {
        assign_tag(&conn, moody_tag, *id).await;
    }
    assign_tag(&conn, character_tag, target).await;
    assign_tag(&conn, moody_tag, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready", "{body:?}");
    // Own tag identity + custom tag; neither provider Wolverine merges.
    assert_eq!(body["target_feature_count"], 2, "{body:?}");
    let keys = contribution_keys(&body);
    assert!(
        keys.contains(&("custom".to_string(), "tag:moody".to_string())),
        "{keys:?}"
    );
    assert!(
        !keys
            .iter()
            .any(|(ns, id)| ns == "character" && (id == "9001" || id == "9002")),
        "ambiguous tag must not merge into either provider id: {keys:?}"
    );
}

/// #7170: two distinct provider IDs that share one alternate label stay
/// ambiguous; a tag naming that shared alias keeps its own identity and
/// does not double-vote alongside either canonical feature.
#[tokio::test]
async fn shared_alias_stays_ambiguous_and_tag_keeps_own_identity() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-shared-alias").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Shared Alias").await;
    let mut rated_ids = Vec::new();
    for (index, rating) in [5.0, 4.0, 5.0].into_iter().enumerate() {
        let id = issue(
            &conn,
            thread_id,
            &format!("{}", index + 1),
            index as i32 + 1,
            "read",
        )
        .await;
        // Two distinct provider IDs both observed under the alternate
        // label "Logan"; neither is globally unambiguous.
        let character_id = 9001 + (index % 2) as i64;
        metadata_identity(
            &conn,
            id,
            &format!("cv-shared-alias-{user_id}-{index}-{}", unique_suffix()),
            json!({
                "creator_credits": [credit(100, "Writer One", "writer")],
                "characters": [{"id": character_id, "name": "Wolverine"}],
                "character_credits": [{"id": character_id, "name": "Logan"}],
            }),
        )
        .await;
        rate(&conn, user_id, thread_id, id, rating).await;
        rated_ids.push(id);
    }
    let target = issue(&conn, thread_id, "9", 9, "unread").await;
    metadata_identity(
        &conn,
        target,
        &format!("cv-shared-alias-target-{}", unique_suffix()),
        json!({
            "creator_credits": [credit(100, "Writer One", "writer")],
            "characters": [{"id": 9001, "name": "Wolverine"}],
            "character_credits": [{"id": 9001, "name": "Logan"}],
        }),
    )
    .await;
    let logan_tag = make_tag(&conn, "character:logan", "global", None).await;
    let moody_tag = make_tag(&conn, "moody", "global", None).await;
    for id in &rated_ids {
        assign_tag(&conn, moody_tag, *id).await;
    }
    assign_tag(&conn, logan_tag, target).await;
    assign_tag(&conn, moody_tag, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready", "{body:?}");
    // The shared alias does not prove either provider ID: the tag keeps
    // its own `character/tag:logan` identity instead of merging into 9001
    // or 9002 (so target_feature_count is 4, not 3). The canonical
    // character feature (from "Wolverine") and the proven writer and
    // custom Moody features are all present.
    assert_eq!(body["target_feature_count"], 4, "{body:?}");
    let keys = contribution_keys(&body);
    assert!(
        keys.contains(&("character".to_string(), "9001".to_string())),
        "canonical character must still be present: {keys:?}"
    );
    assert!(
        !keys
            .iter()
            .any(|(ns, id)| ns == "character" && id == "9002"),
        "shared alias must not merge into the second provider id: {keys:?}"
    );
    assert!(
        keys.contains(&("creator:writer".to_string(), "100".to_string())),
        "{keys:?}"
    );
    assert!(
        keys.contains(&("custom".to_string(), "tag:moody".to_string())),
        "{keys:?}"
    );
    // The ambiguous alias tag has no matching history evidence, so it
    // does not appear in contributions even though it is a target feature.
    assert!(
        !keys
            .iter()
            .any(|(ns, id)| ns == "character" && id == "tag:logan"),
        "ambiguous alias tag must not contribute: {keys:?}"
    );
}
