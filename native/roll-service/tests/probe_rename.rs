#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Temporary probe: A10 rename + unrelated same-title order (#7355).

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use global_cbl_common::*;
use serde_json::Value;

#[tokio::test]
async fn probe_rename_and_same_title() {
    let (state, _guard) = setup().await;
    let author = register(&state, "probe-author").await;
    let reader = register(&state, "probe-reader").await;
    let other = register(&state, "probe-other").await;
    seed_world(&state, author.id, reader.id, other.id).await;

    let authored_list: i32 = {
        let conn = state.pool.get().await.unwrap();
        let list_id: i32 = conn
            .query_one(
                "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
                 VALUES ($1, 'My private original', 'loose', NOW(), NOW()) RETURNING id",
                &[&author.id],
            ).await.unwrap().get(0);
        conn.execute(
            "INSERT INTO global_cbl_definitions \
               (id, definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, created_at, updated_at) \
             VALUES (9441, 'authored:mine-original', 'Supergirl', '', 'loose', $1, $2, NOW(), NOW())",
            &[&author.id, &list_id],
        ).await.unwrap();
        list_id
    };
    insert_definition(&state, 9440, "authored:same-title", "Supergirl", "", other.id, None).await;

    // A (author) default discover: 9441 hidden, 9440 visible.
    let (status, hidden) = authed(&state, "GET", "/api/v2/globalCblDefinitions?page_size=50", &author, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!definition_ids(&hidden).contains(&9441), "default hides authored: {hidden}");
    assert!(definition_ids(&hidden).contains(&9440), "default keeps same-title: {hidden}");

    // A include_mine: both, each exactly once.
    let (status, mine) = authed(&state, "GET", "/api/v2/globalCblDefinitions?page_size=50&include_mine=true", &author, None).await;
    assert_eq!(status, StatusCode::OK);
    let m = definition_ids(&mine);
    assert_eq!(m.iter().filter(|id| **id == 9441).count(), 1, "mine reveals authored once: {mine}");
    assert_eq!(m.iter().filter(|id| **id == 9440).count(), 1, "same title stays distinct: {mine}");

    // A renames ONLY the personal original (authored fields propagate through
    // the definition edit path; here we rename the definition like the editor).
    {
        let conn = state.pool.get().await.unwrap();
        conn.execute("UPDATE global_cbl_definitions SET name = 'Supergirl (own)' WHERE id = 9441", &[]).await.unwrap();
    }
    let (status, after_rename) = authed(&state, "GET", "/api/v2/globalCblDefinitions?page_size=50", &author, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!definition_ids(&after_rename).contains(&9441), "after rename default: {after_rename}");
    let (status, after_rename_mine) = authed(&state, "GET", "/api/v2/globalCblDefinitions?page_size=50&include_mine=true", &author, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(definition_ids(&after_rename_mine).contains(&9441), "after rename include: {after_rename_mine}");
    let own = definition_by_id(&after_rename_mine, 9441);
    assert_eq!(own["my_custom_cbl_list_id"], authored_list);
    assert_eq!(own["my_adoption_id"], Value::Null);

    // B sees both as ordinary public orders and never A's private id.
    let (status, b_view) = authed(&state, "GET", "/api/v2/globalCblDefinitions?page_size=50", &reader, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(definition_ids(&b_view).contains(&9441), "reader sees public order: {b_view}");
    let seen = definition_by_id(&b_view, 9441);
    assert_eq!(seen["my_custom_cbl_list_id"], Value::Null);
    assert_eq!(seen["authority_custom_cbl_list_id"], Value::Null);
    let _ = authored_list;
}
