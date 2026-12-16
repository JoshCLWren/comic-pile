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
fn hydration_budget_never_consumes_the_response_margin() {
    // No mounted request deadline (direct calls, tooling): the plain
    // best-effort budget applies unchanged.
    assert_eq!(hydration_budget(None), Duration::from_secs(4));
    // A request with time to spare keeps the full budget.
    assert_eq!(
        hydration_budget(Some(Duration::from_secs(30))),
        Duration::from_secs(4)
    );
    // A slow commit leaves only the excess over the margin for provider work,
    // so the already-committed adoption still answers inside its deadline.
    assert_eq!(
        hydration_budget(Some(Duration::from_secs(2))),
        Duration::from_millis(1500)
    );
    assert_eq!(
        hydration_budget(Some(Duration::from_millis(501))),
        Duration::from_millis(1)
    );
    assert_eq!(
        hydration_budget(Some(Duration::from_millis(500))),
        Duration::ZERO
    );
    assert_eq!(
        hydration_budget(Some(Duration::from_millis(250))),
        Duration::ZERO
    );
    assert_eq!(hydration_budget(Some(Duration::ZERO)), Duration::ZERO);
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
