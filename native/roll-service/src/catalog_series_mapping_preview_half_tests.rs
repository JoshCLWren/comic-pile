//! #6342 fractional issue-label tests for the Queue bootstrap preview.
//! Included from `catalog_series_mapping_preview::tests` via `#[path]`.

use super::*;

    // -----------------------------------------------------------------------
    // #6342: fractional issue labels in Queue bootstrap preview.
    // -----------------------------------------------------------------------

    async fn seed_half_mapping_thread(connection: &tokio_postgres::Client) {
        connection
            .batch_execute(
                r#"
                INSERT INTO users (id, username, created_at, is_admin)
                VALUES (9002, 'map-series-half-preview', now(), false);
                INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                VALUES (561078, 9002, 'Half Volume (2024)', 0, 1, 'active', 100, now(),
                        false, false, '[]', false);
                INSERT INTO issues
                    (id, thread_id, issue_number, status, created_at, position)
                SELECT 5611000 + n, 561078, n::text, 'unread', now(), n
                FROM generate_series(1, 99) AS n;
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                VALUES (5611100, 561078, '1/2', 'unread', now(), 100);
                "#,
            )
            .await
            .expect("seed half mapping thread");
    }

    fn half_provider_payloads() -> (Value, Value) {
        let volume = serde_json::json!({
            "status_code": 1,
            "results": {
                "id": 5610778,
                "name": "Half Volume",
                "publisher": {"name": "DC Comics"},
                "start_year": 2024,
                "count_of_issues": 100,
                "site_detail_url": "https://comicvine.gamespot.com/volume/4050-5610778/",
                "image": null,
            },
        });
        let issues: Vec<Value> = (1..=99_i32)
            .map(|n| {
                serde_json::json!({
                    "id": 5611500 + n,
                    "issue_number": n.to_string(),
                    "name": format!("Issue {n}"),
                    "volume": {"id": 5610778},
                })
            })
            .collect();
        let issues = serde_json::json!({
            "status_code": 1,
            "number_of_total_results": 99,
            "results": issues,
        });
        (volume, issues)
    }

    fn with_half_issue(payloads: (Value, Value), extra: Vec<Value>, total: i64) -> (Value, Value) {
        let (volume, issues) = payloads;
        let mut results = issues
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .expect("results array");
        results.extend(extra);
        let issues = serde_json::json!({
            "status_code": 1,
            "number_of_total_results": total,
            "results": results,
        });
        (volume, issues)
    }

    fn half_provider_payloads_with_unique_half() -> (Value, Value) {
        with_half_issue(
            half_provider_payloads(),
            vec![serde_json::json!({
                "id": 5611600,
                "issue_number": "1/2",
                "name": "Issue 1/2",
                "volume": {"id": 5610778},
            })],
            100,
        )
    }

    fn half_provider_payloads_with_two_halves() -> (Value, Value) {
        with_half_issue(
            half_provider_payloads(),
            vec![
                serde_json::json!({
                    "id": 5611600,
                    "issue_number": "1/2",
                    "name": "Issue 1/2",
                    "volume": {"id": 5610778},
                }),
                serde_json::json!({
                    "id": 5611601,
                    "issue_number": "½",
                    "name": "Issue 1/2 (second)",
                    "volume": {"id": 5610778},
                }),
            ],
            101,
        )
    }

    async fn prime_half_provider_cache(state: &AppState, payloads: (Value, Value)) {
        let fake = state.recording_fake().expect("recording provider fake");
        let (volume, issues) = payloads;
        for payload in [volume, issues] {
            fake.push_ok(
                StatusCode::OK,
                axum::http::HeaderMap::new(),
                Bytes::from(serde_json::to_vec(&payload).expect("provider payload JSON")),
            );
        }
        state
            .comicvine_limits
            .call(
                &state.outbound,
                "volume/4050-5610778",
                "",
                QUEUE_MAPPING_API_KEY,
            )
            .await
            .expect("cache provider volume");
        state
            .comicvine_limits
            .call(
                &state.outbound,
                "issues",
                "&filter=volume:5610778&limit=100&offset=0",
                QUEUE_MAPPING_API_KEY,
            )
            .await
            .expect("cache provider roster");
        assert_eq!(fake.calls().len(), 2, "prime both provider cache entries");
        fake.clear();
    }

    async fn load_half_mapping_preview(
        state: Arc<AppState>,
    ) -> Result<Json<SeriesMappingPreviewResponse>, PreviewError> {
        preview_series_mapping_handler(
            State(state),
            crate::auth::AuthenticatedUser::for_test(9002),
            Bytes::from_static(
                br#"{"origin_issue_id":5611001,"provider":"comicvine","provider_series_external_id":"5610778","scope_mode":"queue_thread_bootstrap"}"#,
            ),
        )
        .await
    }

    async fn commit_half_preview(
        state: Arc<AppState>,
        preview: &SeriesMappingPreviewResponse,
        idempotency_key: &str,
    ) -> catalog_commit::CommitResponse {
        let approved: Vec<String> = preview
            .rows
            .iter()
            .filter(|row| row.default_selected)
            .map(|row| row.row_id.clone())
            .collect();
        let Json(committed) = catalog_commit::commit_series_mapping_handler(
            State(state),
            crate::auth::AuthenticatedUser::for_test(9002),
            axum::Json(catalog_commit::CommitRequest {
                preview_token: preview
                    .preview_token
                    .as_ref()
                    .expect("available preview token")
                    .clone(),
                idempotency_key: idempotency_key.to_string(),
                approved_row_ids: approved,
            }),
        )
        .await
        .expect("selected rows commit");
        committed
    }

    /// #6342 acceptance: issues 1..=99 plus `1/2`, roster with unique regular
    /// issues and no half issue → 99 safe exact rows plus the unselected half
    /// row; the approved regular rows commit.
    #[tokio::test]
    async fn queue_bootstrap_half_preview_reports_99_safe_plus_unselected_half() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        {
            let connection = state.pool.get().await.expect("connection");
            seed_half_mapping_thread(&connection).await;
        }
        let _env = ComicVineKeyEnv::install();
        prime_half_provider_cache(&state, half_provider_payloads()).await;

        let Json(response) = load_half_mapping_preview(state.clone())
            .await
            .expect("half preview should load");
        assert_eq!(response.scope.status, "available");
        assert_eq!(response.counts.safe_exact_match, 99);
        assert_eq!(response.rows.len(), 100);
        let half = response
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2")
            .expect("half row present");
        assert_eq!(half.classification, "unresolved");
        assert!(!half.default_selected);
        assert!(!half.proposed_mapping);

        let committed =
            commit_half_preview(state.clone(), &response, "queue-half-preview-99").await;
        assert_eq!(committed.confirmed_issue_ids.len(), 99);
        // The unselected 1/2 row is not approved, but it remains individually
        // actionable: the commit reports it as needing review instead of
        // failing or silently dropping it.
        assert_eq!(committed.needs_review_issue_ids, vec![5611100]);

        let connection = state.pool.get().await.expect("connection");
        let confirmed: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
                 JOIN issues i ON i.id = m.issue_id
                 WHERE i.thread_id = 561078 AND m.status = 'confirmed'",
                &[],
            )
            .await
            .expect("reload confirmed mappings")
            .get(0);
        assert_eq!(confirmed, 99);
    }

    /// #6342 acceptance: with a unique provider half issue the half row is
    /// proposed and commits.
    #[tokio::test]
    async fn queue_bootstrap_unique_provider_half_preview_proposes_and_commits() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        {
            let connection = state.pool.get().await.expect("connection");
            seed_half_mapping_thread(&connection).await;
        }
        let _env = ComicVineKeyEnv::install();
        // Roster includes a unique half issue (issue_number "1/2").
        prime_half_provider_cache(&state, half_provider_payloads_with_unique_half()).await;

        let Json(response) = load_half_mapping_preview(state.clone())
            .await
            .expect("half preview should load");
        assert_eq!(response.scope.status, "available");
        assert_eq!(response.counts.safe_exact_match, 100);
        let half = response
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2")
            .expect("half row present");
        assert_eq!(half.classification, "safe_exact_match");
        assert!(half.default_selected);

        let committed =
            commit_half_preview(state.clone(), &response, "queue-half-preview-unique").await;
        assert_eq!(committed.confirmed_issue_ids.len(), 100);
    }

    /// #6342 acceptance: with two plausible half candidates the half row stays
    /// unselected and reviewable while the regular rows remain selectable and
    /// committable.
    #[tokio::test]
    async fn queue_bootstrap_two_half_candidates_stay_reviewable_preview() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        {
            let connection = state.pool.get().await.expect("connection");
            seed_half_mapping_thread(&connection).await;
        }
        let _env = ComicVineKeyEnv::install();
        prime_half_provider_cache(&state, half_provider_payloads_with_two_halves()).await;

        let Json(response) = load_half_mapping_preview(state.clone())
            .await
            .expect("half preview should load");
        assert_eq!(response.scope.status, "available");
        assert_eq!(response.counts.safe_exact_match, 99);
        assert_eq!(response.counts.needs_review_ambiguous, 1);
        let half = response
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2")
            .expect("half row present");
        assert_eq!(half.classification, "needs_review_ambiguous");
        assert!(!half.default_selected);

        // Regular rows remain committable while the ambiguous half row is not approved.
        let committed =
            commit_half_preview(state.clone(), &response, "queue-half-preview-ambiguous").await;
        assert_eq!(committed.confirmed_issue_ids.len(), 99);
    }
