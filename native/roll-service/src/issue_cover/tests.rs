use super::*;

#[test]
fn cover_extraction_and_sql_share_one_precedence() {
    let metadata = json!({
        "image": {"medium_url": "https://example.test/image.jpg"},
        "primary_image": "https://example.test/primary.jpg",
        "raw_provider_payload": {"image": {"original_url": "https://example.test/raw.jpg"}},
        "cover_image_url": "https://example.test/cover.jpg"
    });
    assert_eq!(
        cover_from_metadata(&metadata),
        Some("https://example.test/primary.jpg")
    );
    let without_direct = json!({"image": {"small_url": " https://example.test/small.jpg "}});
    assert_eq!(
        cover_from_metadata(&without_direct),
        Some("https://example.test/small.jpg")
    );
    let raw_only =
        json!({"raw_provider_payload": {"primary_image": "https://example.test/raw-primary.jpg"}});
    assert_eq!(
        cover_from_metadata(&raw_only),
        Some("https://example.test/raw-primary.jpg")
    );
    assert_eq!(cover_from_metadata(&json!({})), None);
    let sql = cover_sql("x.metadata_json");
    assert!(sql.starts_with("COALESCE("));
    for expected in [
        "x.metadata_json->>'primary_image'",
        "x.metadata_json#>>'{image,original_url}'",
        "x.metadata_json#>>'{raw_provider_payload,image,icon_url}'",
        "x.metadata_json#>>'{raw_provider_payload,primary_image}'",
        "x.metadata_json->>'cover_image_url'",
    ] {
        assert!(sql.contains(expected), "missing {expected} in {sql}");
    }
    assert!(!sql.contains("$1"), "cover SQL must not consume bind slots");
}

#[test]
fn unsafe_cover_schemes_are_missing_art_and_fall_through_by_candidate() {
    // A stored local-file value in the highest-precedence slot must not shadow
    // a valid provider cover in a later slot (#7128).
    let metadata = json!({
        "primary_image": "file:///covers/local.jpg",
        "image": {"original_url": "https://example.test/cover.jpg"}
    });
    assert_eq!(
        cover_from_metadata(&metadata),
        Some("https://example.test/cover.jpg")
    );
    let only_file = json!({
        "primary_image": "file:///covers/local.jpg",
        "image": {"original_url": "FILE:///covers/other.jpg"}
    });
    assert_eq!(cover_from_metadata(&only_file), None);
    let patch = json!({
        "id": 7,
        "image": {
            "original_url": "file:///covers/local.jpg",
            "super_url": "https://example.test/super.jpg"
        }
    });
    assert_eq!(
        cover_patch_from_provider_row(&patch),
        Some(json!({"primary_image": "https://example.test/super.jpg"}))
    );
    assert_eq!(is_safe_cover_url("https://example.test/cover.jpg"), true);
    assert_eq!(is_safe_cover_url("http://example.test/cover.jpg"), true);
    assert_eq!(is_safe_cover_url("/covers/local.jpg"), true);
    assert_eq!(is_safe_cover_url("covers/relative.jpg"), true);
    assert_eq!(is_safe_cover_url("//cdn.example.test/cover.jpg"), true);
    assert_eq!(is_safe_cover_url("blob:https://example.test/uuid"), true);
    assert_eq!(is_safe_cover_url("data:image/png;base64,AAAA"), true);
    assert_eq!(
        is_safe_cover_url("data:text/html,<script>1</script>"),
        false
    );
    assert_eq!(is_safe_cover_url("file:///covers/x.jpg"), false);
    assert_eq!(is_safe_cover_url("FILE:///covers/x.jpg"), false);
    assert_eq!(is_safe_cover_url("javascript:alert(1)"), false);
    assert_eq!(is_safe_cover_url("java\tscript:alert(1)"), false);
    assert_eq!(is_safe_cover_url(""), false);
    assert_eq!(
        is_safe_external_link("https://comicvine.gamespot.com/1"),
        true
    );
    assert_eq!(is_safe_external_link("/thread/1"), true);
    assert_eq!(is_safe_external_link("file:///etc/passwd"), false);
    assert_eq!(is_safe_external_link("data:image/png;base64,AAAA"), false);
}

#[test]
fn cover_sql_guards_every_candidate_and_keeps_no_bind_slots() {
    let sql = cover_sql("x.metadata_json");
    assert!(
        sql.contains("'^https?://'"),
        "SQL must allow http(s): {sql}"
    );
    assert!(sql.contains("'^blob:'"), "SQL must allow blob: {sql}");
    assert!(
        sql.contains("data:image/"),
        "SQL must allow image data: {sql}"
    );
    assert!(!sql.contains("$1"), "cover SQL must not consume bind slots");
    // Each candidate is guarded independently so COALESCE falls through to
    // the next safe size instead of returning the unsafe first value.
    let guards = sql.matches("CASE WHEN").count();
    assert!(
        guards >= 20,
        "expected a guard per candidate, got {guards}: {sql}"
    );
}

#[test]
fn provider_patch_omits_null_cover_and_keeps_first_nonempty_size() {
    let payload = json!({"id": 42, "image": {"original_url": "", "super_url": " https://example.test/super.jpg "}});
    assert_eq!(
        cover_patch_from_provider_row(&payload),
        Some(json!({"primary_image": "https://example.test/super.jpg"}))
    );
    assert_eq!(
        cover_patch_from_provider_row(&json!({"id": 42, "image": null})),
        None
    );
    assert_eq!(
        cover_patch_from_provider_row(&json!({"id": 42, "image": {"original_url": "  "}})),
        None
    );
}

#[test]
fn cover_id_batches_are_bounded_and_deduplicated() {
    let ids: Vec<String> = (1..=205)
        .map(|n| n.to_string())
        .chain(
            [" 42 ", "bad", "", "999999999999999999999999"]
                .iter()
                .map(|s| s.to_string()),
        )
        .collect();
    let chunks = cover_id_chunks(&ids);
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].len(), 100);
    assert_eq!(chunks[0][0], "1");
    assert!(chunks
        .iter()
        .flatten()
        .all(|id| id.bytes().all(|b| b.is_ascii_digit())));
    assert_eq!(cover_id_chunks(&[]).len(), 0);
}

#[test]
fn adopted_ids_are_read_from_the_durable_selection() {
    let selections = json!({"adopted_issue_ids": [7, 7, 9, -1, "bad", 11]});
    assert_eq!(adopted_issue_ids(Some(&selections)), vec![7, 9, 11]);
    assert_eq!(adopted_issue_ids(None), Vec::<i32>::new());
    assert_eq!(adopted_issue_ids(Some(&json!({}))), Vec::<i32>::new());
}

#[tokio::test]
async fn batched_cover_fetch_uses_one_bounded_request_per_chunk() {
    let previous = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let fake = Arc::new(crate::outbound::RecordingFakeOutbound::new());
    let body = json!({
        "status_code": 1,
        "results": [
            {"id": 7, "image": {"original_url": "https://example.test/7.jpg"}},
            {"id": 9, "image": {}}
        ]
    });
    fake.push_ok(
        axum::http::StatusCode::OK,
        axum::http::HeaderMap::new(),
        bytes::Bytes::from(body.to_string()),
    );
    let outbound: Arc<dyn OutboundHttp> = fake.clone();
    let patches = fetch_cover_patches(
        &ComicVineLimits::default(),
        &outbound,
        &["7".to_owned(), "9".to_owned(), "7".to_owned()],
    )
    .await;
    assert_eq!(
        patches,
        vec![(
            "7".to_owned(),
            json!({"primary_image": "https://example.test/7.jpg"})
        )]
    );
    let calls = fake.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].path.contains("filter=id:7|9"));
    assert!(calls[0].path.contains("field_list=id,image"));
    match previous {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
}

#[test]
fn adoption_commits_are_registered_from_their_handlers() {
    let doc = serde_json::to_value(super::contract_routes().into_openapi()).unwrap();
    let mut operations = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            assert_eq!(operation["tags"][0], "issue-identity", "{method} {path}");
            assert!(operation["security"][0].get("HTTPBearer").is_some());
            operations.push(format!(
                "{method} {path} {}",
                operation["operationId"].as_str().unwrap()
            ));
        }
    }
    operations.sort();
    assert_eq!(
        operations,
        ["post /api/v2/reading-lists/{list_id}/adoption-commits cbl_adoption_commit"]
    );
}
