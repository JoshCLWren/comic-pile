#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6944: bounded server-side search for shared CBL definitions.
//!
//! DB-backed HTTP tests: a definition beyond the first browse page is
//! reachable by literal search, the cursor is bound to its query, same-name
//! adaptations stay distinct, empty search keeps browse behavior, `%`/`_` are
//! literal, and personal adoption overlays never leak across callers.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::*;
use serde_json::Value;
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn insert_definition(
    state: &Arc<AppState>,
    id: i32,
    definition_key: &str,
    name: &str,
    description: &str,
    authority_user_id: i32,
    source_cbl_source_list_id: Option<i32>,
) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO global_cbl_definitions \
           (id, definition_key, name, description, mode, authority_user_id, \
            source_cbl_source_list_id, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, 'loose', $5, $6, NOW(), NOW())",
        &[
            &id,
            &definition_key,
            &name,
            &description,
            &authority_user_id,
            &source_cbl_source_list_id,
        ],
    )
    .await
    .unwrap();
}

fn definition_ids(body: &Value) -> Vec<i32> {
    body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|definition| definition["id"].as_i64().unwrap() as i32)
        .collect()
}

fn definition_by_id(body: &Value, id: i32) -> &Value {
    body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|definition| definition["id"].as_i64() == Some(i64::from(id)))
        .unwrap_or_else(|| panic!("definition {id} missing from {body}"))
}

#[tokio::test]
async fn search_finds_a_definition_beyond_page_one_and_binds_the_cursor_to_its_query() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-search-authority").await;
    let reader = register(&state, "global-search-reader").await;
    seed_world(&state, authority.id, reader.id, reader.id).await;
    for (id, key, name) in [
        (9410, "authored:alpha-anthology", "Alpha Anthology"),
        (9411, "authored:beta-brigade", "Beta Brigade"),
        (9412, "authored:searchable-one", "Searchable One"),
        (9413, "authored:searchable-two", "Searchable Two"),
        (9414, "authored:searchable-three", "Searchable Three"),
    ] {
        insert_definition(&state, id, key, name, "", authority.id, None).await;
    }

    // Browsing page one does not contain the custom definition; searching does.
    let (status, first) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=2",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert!(!definition_ids(&first).contains(&CUSTOM_DEF));

    let (status, found) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=custom&page_size=2",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    assert_eq!(definition_ids(&found), vec![CUSTOM_DEF]);
    assert!(
        found["next_page_token"].is_null(),
        "an exact page must not claim a continuation: {found}"
    );

    // A filtered continuation advances, but only under the query it was
    // issued for.
    let (status, search_page) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=searchable&page_size=1",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{search_page}");
    let token = search_page["next_page_token"].as_str().unwrap().to_owned();
    for mismatched in [
        format!("/api/v2/globalCblDefinitions?q=other&page_size=1&page_token={token}"),
        format!("/api/v2/globalCblDefinitions?page_size=1&page_token={token}"),
    ] {
        let (status, body) = authed(&state, "GET", &mismatched, &reader, None).await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "replayed cursor must be rejected: {body}"
        );
    }
    let (status, continued) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?q=searchable&page_size=1&page_token={token}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{continued}");
    assert_ne!(
        definition_ids(&search_page)[0],
        definition_ids(&continued)[0],
        "same-query continuation must advance"
    );

    // Request-supplied search text is bounded.
    let too_long = "x".repeat(201);
    let (status, body) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?q={too_long}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn search_retains_distinct_same_name_adaptations_across_pages() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-twin-authority").await;
    let reader = register(&state, "global-twin-reader").await;
    seed_world(&state, authority.id, reader.id, reader.id).await;
    insert_definition(
        &state,
        9420,
        "authored:twin-first",
        "Twin Adaptation",
        "first adaptation",
        authority.id,
        None,
    )
    .await;
    insert_definition(
        &state,
        9421,
        "source_list:9201:twin",
        "Twin Adaptation",
        "second adaptation",
        authority.id,
        Some(9201),
    )
    .await;

    let (status, page_one) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=twin%20adaptation&page_size=1",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page_one}");
    assert_eq!(definition_ids(&page_one), vec![9420]);
    let token = page_one["next_page_token"].as_str().unwrap().to_owned();
    let (status, page_two) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?q=twin%20adaptation&page_size=1&page_token={token}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{page_two}");
    assert_eq!(
        definition_ids(&page_two),
        vec![9421],
        "same-name adaptations stay distinct rows, not one deduplicated name"
    );
    assert_eq!(page_one["definitions"][0]["name"], "Twin Adaptation");
    assert_eq!(page_two["definitions"][0]["name"], "Twin Adaptation");
    assert_ne!(
        page_one["definitions"][0]["description"],
        page_two["definitions"][0]["description"]
    );
    assert_eq!(
        page_one["definitions"][0]["source_path"],
        Value::Null,
        "an authored adaptation has no source provenance"
    );
    assert_eq!(
        page_two["definitions"][0]["source_path"], "Marvel/Shared Event.cbl",
        "a source-backed adaptation carries its linked path"
    );
    assert_eq!(
        page_two["definitions"][0]["source_repository"],
        "JoshCLWren/CBL-ReadingLists"
    );
}

#[tokio::test]
async fn empty_search_browses_and_search_wildcards_are_literal() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-literal-authority").await;
    let reader = register(&state, "global-literal-reader").await;
    seed_world(&state, authority.id, reader.id, reader.id).await;
    insert_definition(
        &state,
        9430,
        "authored:percent",
        "100% Pure",
        "",
        authority.id,
        None,
    )
    .await;
    insert_definition(
        &state,
        9431,
        "authored:ex",
        "100X Pure",
        "",
        authority.id,
        None,
    )
    .await;
    insert_definition(
        &state,
        9432,
        "authored:underscore",
        "Under_score",
        "",
        authority.id,
        None,
    )
    .await;

    // Omitted, empty and blank search are the same browse query, including
    // for a continuation token issued by the browse.
    let (status, browse) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=50",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{browse}");
    for uri in [
        "/api/v2/globalCblDefinitions?page_size=50&q=",
        "/api/v2/globalCblDefinitions?page_size=50&q=%20%20",
    ] {
        let (status, body) = authed(&state, "GET", uri, &reader, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(definition_ids(&body), definition_ids(&browse));
    }
    let (status, browse_page) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?page_size=1",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{browse_page}");
    let browse_token = browse_page["next_page_token"].as_str().unwrap().to_owned();
    let (status, _) = authed(
        &state,
        "GET",
        &format!("/api/v2/globalCblDefinitions?page_size=1&q=&page_token={browse_token}"),
        &reader,
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "blank search resumes a browse cursor"
    );

    // `%` and `_` in the term are literal characters, never LIKE wildcards.
    let (status, percent) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=100%25",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{percent}");
    assert_eq!(definition_ids(&percent), vec![9430]);
    let (status, underscore) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=100_",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{underscore}");
    assert!(
        definition_ids(&underscore).is_empty(),
        "`_` must not match an arbitrary character: {underscore}"
    );
    let (status, literal_underscore) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=under_",
        &reader,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{literal_underscore}");
    assert_eq!(definition_ids(&literal_underscore), vec![9432]);
}

#[tokio::test]
async fn personal_adoption_markers_are_isolated_and_duplicate_adoptions_do_not_multiply_rows() {
    let (state, _guard) = setup().await;
    let authority = register(&state, "global-overlay-authority").await;
    let adopter = register(&state, "global-overlay-adopter").await;
    let bystander = register(&state, "global-overlay-bystander").await;
    seed_world(&state, authority.id, adopter.id, bystander.id).await;

    let (status, adopted) = authed(
        &state,
        "POST",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}/adoptions"),
        &adopter,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{adopted}");
    let adoption_id = adopted["adoption_id"].as_i64().unwrap();
    let list_id = adopted["custom_cbl_list_id"].as_i64().unwrap();
    let conn = state.pool.get().await.unwrap();
    // Personal pending evidence belongs only to its owner.
    conn.execute(
        "INSERT INTO global_cbl_definition_unresolved_references \
           (definition_id, custom_cbl_list_id, \"position\", evidence_json, created_at) \
         VALUES ($1, $2, 9, '{\"scope\":\"adopter_participation\"}'::jsonb, NOW())",
        &[&SOURCE_DEF, &(list_id as i32)],
    )
    .await
    .unwrap();
    // A legacy duplicate adoption for the same reader+definition must not
    // duplicate the definition row or shift the page window.
    let duplicate_list: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
             VALUES ($1, 'Duplicate overlay', 'loose', NOW(), NOW()) RETURNING id",
            &[&adopter.id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO global_cbl_definition_adoptions \
           (id, definition_id, user_id, custom_cbl_list_id, adopted_at) \
         VALUES (9999, $1, $2, $3, NOW())",
        &[&SOURCE_DEF, &adopter.id, &duplicate_list],
    )
    .await
    .unwrap();

    let (status, adopter_body) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=Shared%20Source&page_size=50&include_mine=true",
        &adopter,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{adopter_body}");
    let matching: Vec<&Value> = adopter_body["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|definition| definition["id"].as_i64() == Some(i64::from(SOURCE_DEF)))
        .collect();
    assert_eq!(matching.len(), 1, "one row per definition: {adopter_body}");
    let mine = matching[0];
    assert_eq!(mine["my_adoption_id"], adoption_id);
    assert_eq!(mine["my_custom_cbl_list_id"], list_id);
    assert_eq!(mine["my_resolved_entry_count"], 3);
    assert_eq!(mine["my_unresolved_reference_count"], 1);
    assert_eq!(
        mine["adopter_count"], 2,
        "authority + adopter, counted once per reader"
    );

    let (status, bystander_body) = authed(
        &state,
        "GET",
        "/api/v2/globalCblDefinitions?q=Shared%20Source&page_size=50",
        &bystander,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{bystander_body}");
    let other = definition_by_id(&bystander_body, SOURCE_DEF);
    assert_eq!(other["my_adoption_id"], Value::Null);
    assert_eq!(other["my_custom_cbl_list_id"], Value::Null);
    assert_eq!(other["my_resolved_entry_count"], 0);
    assert_eq!(other["my_unresolved_reference_count"], 0);
    assert_eq!(
        other["adopter_count"], 2,
        "the shared adoption count is not caller state"
    );
}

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
    insert_definition(&state, 9440, "authored:public-order", "AAA Public Order", "", other.id, None).await;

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
    assert_ne!(status, StatusCode::OK, "private list must not open: {denied}");
}
