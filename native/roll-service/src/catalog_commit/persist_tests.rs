//! Database tests for commit persistence (moved from `catalog_commit.rs`, #7428).

use super::*;

#[tokio::test]
async fn persist_commit_writes_identity_mappings_and_receipt() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut connection = state.pool.get().await.expect("database connection");
    connection
        .batch_execute(
            r#"INSERT INTO users (id, username, created_at, is_admin)
             VALUES (1, 'catalog-commit-test', now(), false);
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, queue_position, status,
                  total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                  queue_position_is_manual)
             VALUES (10, 1, 'Test Series', 1, 1, 'active', 1, now(), false, false,
                     '[]', false);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);
             INSERT INTO external_identities
                 (provider, entity_type, external_id, external_url, metadata_json,
                  created_at, updated_at)
             VALUES ('comicvine', 'series', '10',
                     'https://comicvine.example/series-10',
                     '{"name":"Trusted Series","publisher":{"id":9,"name":""}}'::jsonb,
                     now(), now());"#,
        )
        .await
        .expect("seed catalog commit schema");

    let mut approved_rows = vec![serde_json::json!({
        "issue_id": 100,
        "issue_number": "1",
        "thread_id": 10,
        "provider": "comicvine",
        "external_id": "issue-100",
        "classification": "safe_exact_match",
        "row_id": "issue:100"
    })];
    let roster = vec![serde_json::json!({
        "issue_number":"1", "external_id":"issue-100",
        "_provider_metadata": {"name":"Issue One","issue_number":"1",
            "volume":{"id":10,"name":"Test Series","unused":"raw-only"},
            "image":{"original_url":"https://comicvine.example/cover.jpg"},
            "person_credits":[{"id":7,"name":"Writer","role":"writer"}]}
    })];
    attach_verified_roster_metadata(&mut approved_rows, &roster);
    let response = persist_commit_series_mapping_handler(
        &mut connection,
        1,
        &approved_rows,
        "comicvine",
        "10",
        "catalog-commit-test-key",
        "catalog-commit-test-fingerprint",
        &approved_rows,
        Some(&serde_json::json!({"name": "Test Series",
            "publisher":{"id":9,"name":"Publisher"}})),
        &[],
        "test-correlation",
    )
    .await
    .expect("persist catalog commit");

    assert_eq!(response.confirmed_issue_ids, vec![100]);
    super::confirmed_links::assert_exact_links(&connection).await;
    let mapping = connection
        .query_one(
            "SELECT e.provider, e.external_id, m.status
             FROM issue_external_identity_mappings m
             JOIN external_identities e ON e.id = m.external_identity_id
             WHERE m.issue_id = $1",
            &[&100i32],
        )
        .await
        .expect("identity mapping");
    assert_eq!(mapping.get::<_, String>(0), "comicvine");
    assert_eq!(mapping.get::<_, String>(1), "issue-100");
    assert_eq!(mapping.get::<_, String>(2), "confirmed");
    let issue_metadata: Value = connection
        .query_one(
            "SELECT metadata_json FROM external_identities
         WHERE entity_type = 'issue' AND external_id = 'issue-100'",
            &[],
        )
        .await
        .expect("issue identity metadata")
        .get(0);
    assert_eq!(issue_metadata["name"], "Issue One");
    assert_eq!(issue_metadata["volume"]["name"], "Test Series");
    assert!(issue_metadata["volume"].get("unused").is_none());
    assert_eq!(
        issue_metadata["primary_image"],
        "https://comicvine.example/cover.jpg"
    );
    assert_eq!(issue_metadata["creator_credits"][0]["role"], "writer");
    assert_eq!(
        issue_metadata["raw_provider_payload"]["volume"]["unused"],
        "raw-only"
    );
    let series_metadata: Value = connection
        .query_one(
            "SELECT metadata_json FROM external_identities
         WHERE entity_type = 'series' AND external_id = '10'",
            &[],
        )
        .await
        .expect("series identity metadata")
        .get(0);
    assert_eq!(series_metadata["name"], "Trusted Series");
    assert_eq!(series_metadata["publisher"]["name"], "Publisher");
    connection
        .batch_execute(
            "INSERT INTO external_identities
           (provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES ('comicvine', 'issue', 'candidate-100', '{}'::json, now(), now());
         INSERT INTO issue_external_identity_mappings
           (issue_id, external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, evidence_json)
         SELECT 100, id, 'candidate', 'test', 0.5, now(), now(), '{}'::json
         FROM external_identities WHERE external_id = 'candidate-100';",
        )
        .await
        .expect("seed second valid mapping for origin issue");
    let fake_outbound: std::sync::Arc<dyn crate::outbound::OutboundHttp> =
        std::sync::Arc::new(crate::outbound::RecordingFakeOutbound::new());
    let limits = crate::comicvine_limits::ComicVineLimits::default();
    let plan = build_plan_db(
        &limits,
        &fake_outbound,
        &connection,
        1,
        100,
        "comicvine",
        "10",
        "confirmed_origin",
    )
    .await
    .expect("rebuild local series plan");
    assert_eq!(
        plan["provider_series"]["site_detail_url"],
        "https://comicvine.example/series-10"
    );

    let receipt = connection
        .query_one(
            "SELECT endpoint, response_json
             FROM catalog_commit_receipts
             WHERE user_id = $1 AND idempotency_key = $2",
            &[&1i32, &"catalog-commit-test-key"],
        )
        .await
        .expect("catalog commit receipt");
    assert_eq!(receipt.get::<_, String>(0), COMMIT_ENDPOINT);
    let response_json: Value = receipt.get(1);
    assert_eq!(response_json["idempotency_key"], "catalog-commit-test-key");

    // A second writer with an identical key reaches the receipt unique
    // constraint after provisional identity writes. Roll back and replay
    // the committed response instead of surfacing a spurious 409.
    let replayed = persist_commit_or_replay(
        &mut connection,
        1,
        &approved_rows,
        "comicvine",
        "10",
        "catalog-commit-test-key",
        "catalog-commit-test-fingerprint",
        &approved_rows,
        Some(&serde_json::json!({"name": "Test Series"})),
        &[],
        "test-correlation",
    )
    .await
    .expect("identical receipt must replay after rollback");
    assert_eq!(
        serde_json::to_value(&response).expect("original response JSON"),
        serde_json::to_value(&replayed).expect("replayed response JSON"),
    );

    // Reusing the key with a different request must remain a 409, and
    // must not change the winning receipt.
    let mismatch = persist_commit_or_replay(
        &mut connection,
        1,
        &approved_rows,
        "comicvine",
        "10",
        "catalog-commit-test-key",
        "different-request-fingerprint",
        &approved_rows,
        None,
        &[],
        "test-correlation",
    )
    .await;
    assert!(matches!(
        mismatch,
        Err(ApiError::Conflict(code)) if code == ERROR_IDEMPOTENCY_CONFLICT
    ));
    let stored_after = replay_receipt(
        &connection,
        1,
        "catalog-commit-test-key",
        "catalog-commit-test-fingerprint",
    )
    .await
    .expect("receipt lookup")
    .expect("winning receipt remains");
    assert_eq!(
        serde_json::to_value(&response).expect("original response JSON"),
        serde_json::to_value(&stored_after).expect("stored response JSON"),
    );
}

#[tokio::test]
async fn concurrent_partial_commit_fills_missing_identity_metadata() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut first = state.pool.get().await.expect("first connection");
    let mut second = state.pool.get().await.expect("second connection");
    first
        .batch_execute(
            "INSERT INTO users (id, username, created_at, is_admin)
         VALUES (1, 'catalog-concurrent-test', now(), false);
         INSERT INTO threads (id, user_id, title, issues_remaining,
           queue_position, status, total_issues, created_at, is_blocked,
           is_test, manual_creator_credits, queue_position_is_manual)
         VALUES (10, 1, 'Test Series', 1, 1, 'active', 1,
           now(), false, false, '[]', false);
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (100, 10, '1', 'unread', now(), 1);",
        )
        .await
        .expect("seed concurrent commit");
    let rich = vec![serde_json::json!({
        "issue_id":100, "issue_number":"1", "thread_id":10, "provider":"comicvine",
        "external_id":"issue-100", "classification":"safe_exact_match",
        "row_id":"issue:100", "_provider_metadata":{"name":"Rich Issue","issue_number":"1"}
    })];
    let partial = vec![serde_json::json!({
        "issue_id":100, "issue_number":"1", "thread_id":10, "provider":"comicvine",
        "external_id":"issue-100", "classification":"safe_exact_match",
        "row_id":"issue:100", "_provider_metadata":{"name":"Partial Issue"}
    })];
    let rich_series =
        serde_json::json!({"name":"Rich Series", "publisher":{"name":"Publisher"}});
    let partial_series = serde_json::json!({"name":"Partial Series"});
    let (rich_result, partial_result) = tokio::join!(
        persist_commit_series_mapping_handler(
            &mut first,
            1,
            &rich,
            "comicvine",
            "series-10",
            "rich-key",
            "rich-fp",
            &rich,
            Some(&rich_series),
            &[],
            "test-correlation",
        ),
        persist_commit_series_mapping_handler(
            &mut second,
            1,
            &partial,
            "comicvine",
            "series-10",
            "partial-key",
            "partial-fp",
            &partial,
            Some(&partial_series),
            &[],
            "test-correlation",
        ),
    );
    rich_result.expect("rich commit");
    partial_result.expect("partial concurrent commit");
    let sparse = vec![serde_json::json!({
        "issue_id":100, "issue_number":"1", "thread_id":10, "provider":"comicvine",
        "external_id":"issue-100", "classification":"safe_exact_match", "row_id":"issue:100"
    })];
    persist_commit_series_mapping_handler(
        &mut second,
        1,
        &sparse,
        "comicvine",
        "series-10",
        "sparse-key",
        "sparse-fp",
        &sparse,
        None,
        &[],
        "test-correlation",
    )
    .await
    .expect("sparse follow-up cannot erase metadata");
    let metadata: Value = first
        .query_one(
            "SELECT metadata_json FROM external_identities
         WHERE provider = 'comicvine' AND entity_type = 'issue'
           AND external_id = 'issue-100'",
            &[],
        )
        .await
        .expect("final issue metadata")
        .get(0);
    assert_eq!(metadata["issue_number"], "1");
    let series: Value = first
        .query_one(
            "SELECT metadata_json FROM external_identities
         WHERE provider = 'comicvine' AND entity_type = 'series'
           AND external_id = 'series-10'",
            &[],
        )
        .await
        .expect("final series metadata")
        .get(0);
    assert_eq!(series["publisher"]["name"], "Publisher");
}
