#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7355: Discover hides followed and authored Reading Lists by default and
//! reveals them with `include_mine`, without leaking another reader's IDs.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use global_cbl_common::*;
use serde_json::Value;

#[tokio::test]
async fn discover_hides_followed_and_authored_lists_until_include_mine() {
    let (state, _guard) = setup().await;
    let author = register(&state, "global-mine-author").await;
    let reader = register(&state, "global-mine-reader").await;
    let other = register(&state, "global-mine-other").await;
    seed_world(&state, author.id, reader.id, other.id).await;

    // A creates an order with a live personal original and NO adoption row.
    // The private list ID must stay hidden from another reader.
    let authored_list: i32 = {
        let conn = state.pool.get().await.unwrap();
        let list_id: i32 = conn
            .query_one(
                "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
                 VALUES ($1, 'My private original', 'loose', NOW(), NOW()) RETURNING id",
                &[&author.id],
            )
            .await
            .unwrap()
            .get(0);
        conn.execute(
            "INSERT INTO global_cbl_definitions \
               (id, definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, created_at, updated_at) \
             VALUES (9441, 'authored:mine-original', 'AAA Mine Original', '', 'loose', $1, $2, NOW(), NOW())",
            &[&author.id, &list_id],
        )
        .await
        .unwrap();
        list_id
    };
    // Another reader's public order sorts after the author's definition but
    // must still lead page one when the author's rows are filtered out first.
    insert_definition(
        &state,
        9440,
        "authored:public-order",
        "AAA Public Order",
        "",
        other.id,
        None,
    )
    .await;

    let (status, hidden) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=1",
        &author,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{hidden}");
    assert_eq!(
        definition_ids(&hidden),
        vec![9440],
        "default discover excludes the author's followed and authored lists before slicing: {hidden}"
    );

    let (status, mine_page) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=1&include_mine=true",
        &author,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{mine_page}");
    assert_eq!(
        definition_ids(&mine_page),
        vec![9441],
        "include_mine reveals the authored original in the same ordering: {mine_page}"
    );
    let token = mine_page["next_page_token"].as_str().unwrap().to_owned();
    let (status, mismatched) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?page_size=1&page_token={token}"),
        &author,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a cursor from include_mine must not resume the default discover: {mismatched}"
    );
    let (status, next_mine) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?page_size=1&include_mine=true&page_token={token}"),
        &author,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{next_mine}");
    assert_eq!(definition_ids(&next_mine), vec![9440]);

    let (status, full_mine) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=AAA%20Mine&page_size=50&include_mine=true",
        &author,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{full_mine}");
    let authored = definition_by_id(&full_mine, 9441);
    assert_eq!(authored["my_adoption_id"], Value::Null);
    assert_eq!(authored["my_custom_cbl_list_id"], authored_list);
    assert_eq!(authored["authority_custom_cbl_list_id"], authored_list);
    assert_eq!(authored["is_authority"], true);

    // B sees the shared record but never A's private personal list id and
    // cannot open A's list.
    let (status, public) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=AAA%20Mine&page_size=50",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{public}");
    let seen = definition_by_id(&public, 9441);
    assert_eq!(seen["my_adoption_id"], Value::Null);
    assert_eq!(seen["my_custom_cbl_list_id"], Value::Null);
    assert_eq!(seen["authority_custom_cbl_list_id"], Value::Null);
    assert_eq!(seen["is_authority"], false);
    let (status, denied) = authed(
        &state,
        "GET",
        &format!("/api/v2/reading-lists/{authored_list}"),
        &reader,
        None,
    )
    .await;
    assert_ne!(
        status,
        StatusCode::OK,
        "private list must not open: {denied}"
    );

    // The two foreign keys are independent. Transferring authority does not
    // transfer the original, and a mismatched adoption cannot grant access.
    {
        let conn = state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE global_cbl_definitions SET authority_user_id = $1 WHERE id = 9441",
            &[&reader.id],
        )
        .await
        .unwrap();
        conn.execute(
            "INSERT INTO global_cbl_definition_adoptions \
             (definition_id, user_id, custom_cbl_list_id) VALUES (9441, $1, $2)",
            &[&reader.id, &authored_list],
        )
        .await
        .unwrap();
    }
    let (status, discover) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=AAA%20Mine&page_size=1",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{discover}");
    assert_eq!(definition_ids(&discover), vec![9441]);
    let (status, detail) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions/9441",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    for item in [definition_by_id(&discover, 9441), &detail] {
        assert_eq!(item["is_authority"], true);
        assert_eq!(item["authority_custom_cbl_list_id"], Value::Null);
        assert_eq!(item["my_adoption_id"], Value::Null);
        assert_eq!(item["my_custom_cbl_list_id"], Value::Null);
    }
}
