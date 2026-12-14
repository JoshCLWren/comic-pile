use super::*;

#[tokio::test]
async fn compact_art_is_unique_and_usable_before_paging() {
    let (state, token, owner, _guard) = setup_user("compact").await;
    let conn = state.pool.get().await.unwrap();
    let tid = thread(&conn, owner, "Compact art", 1).await;
    let root = "https://comicvine.gamespot.com/a/uploads";
    for (index, size) in ["original", "scale_large", "scale_medium", "scale_small"]
        .iter()
        .enumerate()
    {
        read_with_cover(
            &conn,
            tid,
            index as i32 + 1,
            &format!("{root}/{size}/42.jpg?v=1"),
        )
        .await;
    }
    read_with_cover(&conn, tid, 5, "not a URL").await;
    let other = "https://cdn.test/uploads/original/42.jpg";
    read_with_cover(&conn, tid, 6, other).await;
    let page = "/api/v2/ambientCovers?limit=2";
    let (status, body) = get(&state, &token, page).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(body["next_page_token"].is_null(), "{body:?}");
    assert!(items
        .iter()
        .any(|i| i["image_url"] == format!("{root}/scale_small/42.jpg?v=1")));
    assert!(items.iter().any(|i| i["image_url"] == other));
}

#[tokio::test]
async fn traversal_is_seeded_and_bound_to_its_cursor() {
    let (state, token, owner, _guard) = setup_user("seeded").await;
    let conn = state.pool.get().await.unwrap();
    let tid = thread(&conn, owner, "Seeded", 1).await;
    for n in 1..=16 {
        read_with_cover(&conn, tid, n, &format!("https://cdn.test/{n}.jpg")).await;
    }
    let page = "/api/v2/ambientCovers?limit=3&seed=11";
    let items = walk_all(&state, &token, page).await;
    assert_eq!(items.len(), 16);
    assert_eq!(
        items,
        walk_all(&state, &token, "/api/v2/ambientCovers?limit=16&seed=11").await
    );
    assert_ne!(
        items,
        walk_all(&state, &token, "/api/v2/ambientCovers?limit=16&seed=12").await
    );
    let (_, body) = get(&state, &token, page).await;
    let cursor = body["next_page_token"].as_str().unwrap();
    let next = format!("/api/v2/ambientCovers?limit=3&page_token={cursor}");
    let (status, body) = get(&state, &token, &next).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["items"].as_array().unwrap(), &items[3..6]);
    let (status, _) = get(&state, &token, &format!("{next}&seed=12")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
