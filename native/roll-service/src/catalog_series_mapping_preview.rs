        crate::test_support::clear_test_volume_roster(volume);
    }

    /// Regression for issue #6589: after mapping one issue, the sibling
    /// preview must offer the remaining unmapped thread siblings as safe exact
    /// matches when the local series identity already exists.
    #[tokio::test]
    async fn confirmed_origin_sibling_preview_matches_unmapped_thread_sibling() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let volume = "6589001";
        crate::test_support::install_test_volume_roster(
            volume,
            serde_json::json!({
                "id": volume,
                "name": "Chew",
                "publisher": "Image",
                "start_year": 2009,
                "count_of_issues": 60,
                "site_detail_url": "https://comicvine.gamespot.com/volume/4050-6589001/",
                "image": null,
            }),
            vec![
                serde_json::json!({
                    "issue_id": 658901,
                    "issue_number": "1",
                    "title": "Taster's Choice, Part 1: Appetizer",
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": "159233",
                    "classification": "unresolved",
                    "_roster_only": true,
                    "_provider_metadata": {"name":"Taster's Choice, Part 1: Appetizer","issue_number":"1"}
                }),
                serde_json::json!({
                    "issue_id": 658902,
                    "issue_number": "2",
                    "title": "Taster's Choice, Part 2: The Last Supper",
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": "159234",
                    "classification": "unresolved",
                    "_roster_only": true,
                    "_provider_metadata": {"name":"Taster's Choice, Part 2: The Last Supper","issue_number":"2"}
                }),
            ],
        );

        let connection = state.pool.get().await.expect("test pool");
        connection
            .batch_execute(
                r#"
                INSERT INTO users (id, username, created_at, is_admin)
                VALUES (96589, 'chew-sibling-preview', now(), false);
                INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                VALUES (65890, 96589, 'Chew', 0, 1, 'active', 2, now(),
                        false, false, '[]', false);
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                VALUES (6589001, 65890, '1', 'unread', now(), 1),
                       (6589002, 65890, '2', 'unread', now(), 2);
                WITH series_identity AS (
                    INSERT INTO external_identities
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'series', '6589001',
                            '{"name":"Chew","publisher":{"name":"Image"},"start_year":2009}'::jsonb,
                            now(), now())
                    RETURNING id
                ), issue_identity AS (
                    INSERT INTO external_identities
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'issue', '159233',
                            '{"name":"Taster''s Choice, Part 1: Appetizer","issue_number":"1","volume":{"id":6589001,"name":"Chew"}}'::jsonb,
                            now(), now())
                    RETURNING id
                )
                INSERT INTO issue_external_identity_mappings
                    (issue_id, external_identity_id, status, evidence_source, confidence,
                     evidence_json, created_at, updated_at)
                SELECT 6589001, id, 'confirmed', 'manual', 1.0, '{}'::json, now(), now()
                FROM issue_identity;
                "#,
            )
            .await
            .expect("seed sibling preview state");

        let Json(response) = preview_series_mapping_handler(
            State(state.clone()),
            crate::auth::AuthenticatedUser::for_test(96589),
            Bytes::from_static(
                br#"{"origin_issue_id": 6589001, "provider": "comicvine", "provider_series_external_id": "6589001"}"#,
            ),
        )
        .await
        .expect("preview should succeed");

        assert_eq!(response.scope.status, "available");
        let issue_two = response
            .rows
            .iter()
            .find(|row| row.issue_id == 6589002)
            .expect("sibling issue #2 row present");
        assert_eq!(issue_two.classification, "safe_exact_match");
        assert!(issue_two.default_selected);
        assert!(issue_two.proposed_mapping);

        crate::test_support::clear_test_volume_roster(volume);
    }

    /// Regression for issue #6589: a roster lookup failure must not be reported
    /// as "no matches" for unmapped siblings. The caller needs a retryable error.
    #[tokio::test]
    async fn confirmed_origin_sibling_preview_surfaces_roster_failure() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        // No roster fixture and no ComicVine key: roster lookup fails.
        let previous = std::env::var("COMICVINE_API_KEY").ok();
        std::env::remove_var("COMICVINE_API_KEY");

        let connection = state.pool.get().await.expect("test pool");
        connection
            .batch_execute(
                r#"
                INSERT INTO users (id, username, created_at, is_admin)
                VALUES (96590, 'chew-sibling-failure', now(), false);
                INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                VALUES (65891, 96590, 'Chew', 0, 1, 'active', 2, now(),
                        false, false, '[]', false);
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                VALUES (6589101, 65891, '1', 'unread', now(), 1),
                       (6589102, 65891, '2', 'unread', now(), 2);
                WITH series_identity AS (
                    INSERT INTO external_identities
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'series', '6589002',
                            '{"name":"Chew","publisher":{"name":"Image"},"start_year":2009}'::jsonb,
                            now(), now())
                    RETURNING id
                ), issue_identity AS (
                    INSERT INTO external_identities
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'issue', '159233',
                            '{"name":"Taster''s Choice, Part 1: Appetizer","issue_number":"1","volume":{"id":6589002,"name":"Chew"}}'::jsonb,
                            now(), now())
                    RETURNING id
                )
                INSERT INTO issue_external_identity_mappings
                    (issue_id, external_identity_id, status, evidence_source, confidence,
                     evidence_json, created_at, updated_at)
                SELECT 6589101, id, 'confirmed', 'manual', 1.0, '{}'::json, now(), now()
                FROM issue_identity;
                "#,
            )
            .await
            .expect("seed sibling preview failure state");

        let result = preview_series_mapping_handler(
            State(state.clone()),
            crate::auth::AuthenticatedUser::for_test(96590),
            Bytes::from_static(
                br#"{"origin_issue_id": 6589101, "provider": "comicvine", "provider_series_external_id": "6589002"}"#,
            ),
        )
        .await;

        match previous {
            Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
            None => std::env::remove_var("COMICVINE_API_KEY"),
        }

        let err = result.expect_err("roster failure must not look like no matches");
        let response = err.into_response();
        assert_eq!(response.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    }

    /// Regression for issue #6589: the sibling preview must still find unmapped
    /// thread siblings when no local series identity row exists yet.
    #[tokio::test]
    async fn confirmed_origin_sibling_preview_matches_when_series_identity_missing() {
        let state = crate::test_support::test_state(1)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let volume = "6589003";
        crate::test_support::install_test_volume_roster(
            volume,
            serde_json::json!({
                "id": volume,
                "name": "Chew",
                "publisher": "Image",
                "start_year": 2009,
                "count_of_issues": 60,
                "site_detail_url": "https://comicvine.gamespot.com/volume/4050-6589003/",
                "image": null,
            }),
            vec![
                serde_json::json!({
                    "issue_id": 659001,
                    "issue_number": "1",
                    "title": "Taster's Choice, Part 1: Appetizer",
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": "159233",
                    "classification": "unresolved",
                    "_roster_only": true,
                    "_provider_metadata": {"name":"Taster's Choice, Part 1: Appetizer","issue_number":"1"}
                }),
                serde_json::json!({
                    "issue_id": 659002,
                    "issue_number": "2",
                    "title": "Taster's Choice, Part 2: The Last Supper",
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": "159234",
                    "classification": "unresolved",
                    "_roster_only": true,
                    "_provider_metadata": {"name":"Taster's Choice, Part 2: The Last Supper","issue_number":"2"}
                }),
            ],
        );

        let connection = state.pool.get().await.expect("test pool");
        connection
            .batch_execute(
                r#"
                INSERT INTO users (id, username, created_at, is_admin)
                VALUES (96591, 'chew-sibling-no-series', now(), false);
                INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                VALUES (65892, 96591, 'Chew', 0, 1, 'active', 2, now(),
                        false, false, '[]', false);
                INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                VALUES (6589201, 65892, '1', 'unread', now(), 1),
                       (6589202, 65892, '2', 'unread', now(), 2);
                WITH issue_identity AS (
                    INSERT INTO external_identities
                        (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                    VALUES ('comicvine', 'issue', '159233',
                            '{"name":"Taster''s Choice, Part 1: Appetizer","issue_number":"1","volume":{"id":6589003,"name":"Chew"}}'::jsonb,
                            now(), now())
                    RETURNING id
                )
                INSERT INTO issue_external_identity_mappings
                    (issue_id, external_identity_id, status, evidence_source, confidence,
                     evidence_json, created_at, updated_at)
                SELECT 6589201, id, 'confirmed', 'manual', 1.0, '{}'::json, now(), now()
                FROM issue_identity;
                "#,
            )
            .await
            .expect("seed sibling preview state without series identity");

        let Json(response) = preview_series_mapping_handler(
            State(state.clone()),
            crate::auth::AuthenticatedUser::for_test(96591),
            Bytes::from_static(
                br#"{"origin_issue_id": 6589201, "provider": "comicvine", "provider_series_external_id": "6589003"}"#,
            ),
        )
        .await
        .expect("preview should succeed");

        assert_eq!(response.scope.status, "available");
        let issue_two = response
            .rows
            .iter()
            .find(|row| row.issue_id == 6589202)
            .expect("sibling issue #2 row present");
        assert_eq!(issue_two.classification, "safe_exact_match");
        assert!(issue_two.default_selected);

        crate::test_support::clear_test_volume_roster(volume);
    }
}
