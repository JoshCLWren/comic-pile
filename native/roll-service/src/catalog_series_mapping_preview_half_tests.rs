//! Half-issue (fractional issue-number) acceptance coverage for the Queue
//! bootstrap preview and the durable commit, split out of
//! `catalog_series_mapping_preview.rs` to keep both files under the line cap.
//! Mounted as `tests::half_issue_tests` inside the parent module.

mod half_issue_tests {
    use super::*;
    use crate::{auth::AuthenticatedUser, catalog_commit, test_support};
    use axum::body::Bytes;
    use serde_json::Value;
    use std::sync::Arc;

    const HALF_VOLUME_ID: &str = "660100";
    const HALF_THREAD_ID: i32 = 6601;
    const HALF_USER_ID: i32 = 9601;
    const HALF_ORIGIN_ISSUE_ID: i32 = 10001;

    fn half_series() -> Value {
        serde_json::json!({
            "id": HALF_VOLUME_ID,
            "name": "Half Volume",
            "publisher": {"name": "DC Comics"},
            "start_year": 2000,
            "count_of_issues": 100,
            "site_detail_url": format!(
                "https://comicvine.gamespot.com/volume/4050-{HALF_VOLUME_ID}/"
            ),
            "image": null,
        })
    }

    /// Provider inventory entries keyed by issue number. Each carries a
    /// provider-owned `issue_id`/`external_id` so it reads as roster
    /// inventory, not an owned issue.
    fn half_roster(numbers: &[&str]) -> Vec<Value> {
        numbers
            .iter()
            .enumerate()
            .map(|(index, number)| {
                let provider_issue_id = 20000 + index as i32 + 1;
                serde_json::json!({
                    "issue_id": provider_issue_id,
                    "issue_number": number,
                    "title": format!("Issue {number}"),
                    "thread_id": null,
                    "thread_title": null,
                    "current_mapping_status": "unresolved",
                    "provider": "comicvine",
                    "external_id": format!("roster-{number}"),
                    "classification": "unresolved",
                    "_roster_only": true,
                    "_provider_metadata": {
                        "name": format!("Issue {number}"),
                        "issue_number": number,
                    },
                })
            })
            .collect()
    }

    async fn seed_half_thread(connection: &tokio_postgres::Client, extra: &[(&str, i32)]) {
        connection
            .execute(
                "INSERT INTO users (id, username, created_at, is_admin)
                 VALUES ($1, $2, now(), false) ON CONFLICT (id) DO NOTHING",
                &[&HALF_USER_ID, &"half-issue-user".to_string()],
            )
            .await
            .expect("seed half issue user");
        connection
            .execute(
                "INSERT INTO threads
                    (id, user_id, title, issues_remaining, queue_position, status,
                     total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                     queue_position_is_manual)
                 VALUES ($1, $2, $3, 0, 1, 'active', $4, now(), false, false, '[]', false)",
                &[
                    &HALF_THREAD_ID,
                    &HALF_USER_ID,
                    &"Half Volume".to_string(),
                    &((99 + extra.len()) as i32),
                ],
            )
            .await
            .expect("seed half issue thread");
        let mut position = 1i32;
        for n in 1..=99i32 {
            connection
                .execute(
                    "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                     VALUES ($1, $2, $3, 'unread', now(), $4)",
                    &[&(10000 + n), &HALF_THREAD_ID, &n.to_string(), &position],
                )
                .await
                .expect("seed half issue");
            position += 1;
        }
        for (number, issue_id) in extra {
            connection
                .execute(
                    "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
                     VALUES ($1, $2, $3, 'unread', now(), $4)",
                    &[issue_id, &HALF_THREAD_ID, number, &position],
                )
                .await
                .expect("seed half extra issue");
            position += 1;
        }
    }

    async fn load_half_preview(
        state: Arc<crate::AppState>,
        origin_issue_id: i32,
    ) -> Result<Json<SeriesMappingPreviewResponse>, PreviewError> {
        preview_series_mapping_handler(
            State(state.clone()),
            AuthenticatedUser::for_test(HALF_USER_ID),
            Bytes::from(format!(
                r#"{{"origin_issue_id":{origin_issue_id},"provider":"comicvine","provider_series_external_id":"{HALF_VOLUME_ID}","scope_mode":"queue_thread_bootstrap"}}"#
            )),
        )
        .await
    }

    async fn commit_half_rows(
        state: Arc<crate::AppState>,
        token: &str,
        idempotency_key: &str,
        approved_row_ids: Vec<String>,
    ) -> Result<Json<catalog_commit::CommitResponse>, ApiError> {
        catalog_commit::commit_series_mapping_handler(
            State(state),
            AuthenticatedUser::for_test(HALF_USER_ID),
            axum::Json(catalog_commit::CommitRequest {
                preview_token: token.to_string(),
                idempotency_key: idempotency_key.to_string(),
                approved_row_ids,
            }),
        )
        .await
    }

    /// A5: regular issues 1 through 99 plus `1/2` against a roster with
    /// unique matching regular issues and no half issue reports 99 safe
    /// exact rows plus the unselected half row; the approved regular rows
    /// commit successfully.
    #[tokio::test]
    async fn queue_bootstrap_half_row_unselected_without_provider_half() {
        let state = test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = state.pool.get().await.expect("connection");
        seed_half_thread(&connection, &[("1/2", 10100)]).await;
        let regular_numbers: Vec<String> = (1..=99i32).map(|n| n.to_string()).collect();
        let regular: Vec<&str> = regular_numbers.iter().map(|s| s.as_str()).collect();
        test_support::install_test_volume_roster(
            HALF_VOLUME_ID,
            half_series(),
            half_roster(&regular),
        );

        let Json(preview) = load_half_preview(state.clone(), HALF_ORIGIN_ISSUE_ID)
            .await
            .expect("half bootstrap preview loads");
        assert_eq!(preview.scope.status, "available");
        assert_eq!(preview.counts.safe_exact_match, 99);
        assert_eq!(preview.rows.len(), 100);

        let half_row = preview
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2")
            .expect("half row present");
        assert_eq!(half_row.classification, "unresolved");
        assert!(!half_row.default_selected);
        assert!(!half_row.proposed_mapping);

        let approved: Vec<String> = preview
            .rows
            .iter()
            .filter(|row| row.default_selected)
            .map(|row| row.row_id.clone())
            .collect();
        assert_eq!(approved.len(), 99);

        let token = preview.preview_token.expect("available preview token");
        let Json(committed) = commit_half_rows(
            state.clone(),
            &token,
            "half-unselected-commit",
            approved.clone(),
        )
        .await
        .expect("approved regular rows commit");

        assert_eq!(committed.confirmed_issue_ids.len(), 99);
        assert_eq!(committed.needs_review_issue_ids, vec![10100]);

        let confirmed: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
                 JOIN issues i ON i.id = m.issue_id
                 WHERE i.thread_id = $1 AND m.status = 'confirmed'",
                &[&HALF_THREAD_ID],
            )
            .await
            .expect("reload confirmed mappings")
            .get(0);
        assert_eq!(confirmed, 99);
        let half_mapped: bool = connection
            .query_one(
                "SELECT EXISTS (
                    SELECT 1 FROM issue_external_identity_mappings m
                    WHERE m.issue_id = $1 AND m.status = 'confirmed'
                )",
                &[&10100i32],
            )
            .await
            .expect("half row unmapped check")
            .get(0);
        assert!(!half_mapped, "unselected half row must not be confirmed");

        test_support::clear_test_volume_roster(HALF_VOLUME_ID);
    }

    /// A6 (unique): a unique provider half issue makes the half row
    /// proposed (`safe_exact_match`) and it commits with the regular rows.
    #[tokio::test]
    async fn queue_bootstrap_unique_half_row_proposed_and_commits() {
        let state = test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = state.pool.get().await.expect("connection");
        seed_half_thread(&connection, &[("1/2", 10100)]).await;
        let roster_number_strings: Vec<String> = (1..=99i32).map(|n| n.to_string()).collect();
        let mut roster_numbers: Vec<&str> =
            roster_number_strings.iter().map(|s| s.as_str()).collect();
        roster_numbers.push("1/2");
        test_support::install_test_volume_roster(
            HALF_VOLUME_ID,
            half_series(),
            half_roster(&roster_numbers),
        );

        let Json(preview) = load_half_preview(state.clone(), HALF_ORIGIN_ISSUE_ID)
            .await
            .expect("unique half preview loads");
        assert_eq!(preview.scope.status, "available");
        assert_eq!(preview.counts.safe_exact_match, 100);
        assert_eq!(preview.rows.len(), 100);

        let half_row = preview
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2")
            .expect("half row present");
        assert_eq!(half_row.classification, "safe_exact_match");
        assert!(half_row.default_selected);
        assert!(half_row.proposed_mapping);
        assert_eq!(half_row.external_id.as_deref(), Some("roster-1/2"));

        let approved: Vec<String> = preview
            .rows
            .iter()
            .filter(|row| row.default_selected)
            .map(|row| row.row_id.clone())
            .collect();
        assert_eq!(approved.len(), 100);

        let token = preview.preview_token.expect("available preview token");
        let Json(committed) = commit_half_rows(
            state.clone(),
            &token,
            "half-unique-commit",
            approved.clone(),
        )
        .await
        .expect("unique half row commits with regular rows");

        assert_eq!(committed.confirmed_issue_ids.len(), 100);
        assert!(committed.needs_review_issue_ids.is_empty());

        let confirmed: i64 = connection
            .query_one(
                "SELECT count(*) FROM issue_external_identity_mappings m
                 JOIN issues i ON i.id = m.issue_id
                 WHERE i.thread_id = $1 AND m.status = 'confirmed'",
                &[&HALF_THREAD_ID],
            )
            .await
            .expect("reload confirmed mappings")
            .get(0);
        assert_eq!(confirmed, 100);

        test_support::clear_test_volume_roster(HALF_VOLUME_ID);
    }

    /// A6 (ambiguous): two plausible provider half candidates leave the
    /// half row unselected and reviewable while the regular rows stay
    /// selectable and committable.
    #[tokio::test]
    async fn queue_bootstrap_two_half_candidates_stay_reviewable() {
        let state = test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = state.pool.get().await.expect("connection");
        seed_half_thread(&connection, &[("1/2", 10100)]).await;
        let roster_number_strings: Vec<String> = (1..=99i32).map(|n| n.to_string()).collect();
        let regular_refs: Vec<&str> =
            roster_number_strings.iter().map(|s| s.as_str()).collect();
        let mut roster_entries: Vec<Value> = half_roster(&regular_refs);
        roster_entries.push(serde_json::json!({
            "issue_id": 20101,
            "issue_number": "1/2",
            "title": "Issue 1/2",
            "thread_id": null,
            "thread_title": null,
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": "roster-half-a",
            "classification": "unresolved",
            "_roster_only": true,
            "_provider_metadata": { "name": "Issue 1/2", "issue_number": "1/2" },
        }));
        roster_entries.push(serde_json::json!({
            "issue_id": 20102,
            "issue_number": "1/2",
            "title": "Issue 1/2",
            "thread_id": null,
            "thread_title": null,
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": "roster-half-b",
            "classification": "unresolved",
            "_roster_only": true,
            "_provider_metadata": { "name": "Issue 1/2", "issue_number": "1/2" },
        }));
        test_support::install_test_volume_roster(HALF_VOLUME_ID, half_series(), roster_entries);

        let Json(preview) = load_half_preview(state.clone(), HALF_ORIGIN_ISSUE_ID)
            .await
            .expect("ambiguous half preview loads");
        assert_eq!(preview.scope.status, "available");
        assert_eq!(preview.counts.safe_exact_match, 99);
        assert_eq!(preview.counts.needs_review_ambiguous, 1);
        assert_eq!(preview.rows.len(), 102);

        let half_row = preview
            .rows
            .iter()
            .find(|row| row.issue_number == "1/2" && row.thread_id.is_some())
            .expect("local half row present");
        assert_eq!(half_row.classification, "needs_review_ambiguous");
        assert!(!half_row.default_selected);
        assert!(!half_row.proposed_mapping);

        let approved: Vec<String> = preview
            .rows
            .iter()
            .filter(|row| row.default_selected)
            .map(|row| row.row_id.clone())
            .collect();
        assert_eq!(approved.len(), 99);

        let token = preview.preview_token.expect("available preview token");
        let Json(committed) = commit_half_rows(
            state.clone(),
            &token,
            "half-ambiguous-commit",
            approved.clone(),
        )
        .await
        .expect("regular rows commit despite ambiguous half");

        assert_eq!(committed.confirmed_issue_ids.len(), 99);
        assert_eq!(committed.needs_review_issue_ids, vec![10100]);

        let half_mapped: bool = connection
            .query_one(
                "SELECT EXISTS (
                    SELECT 1 FROM issue_external_identity_mappings m
                    WHERE m.issue_id = $1 AND m.status = 'confirmed'
                )",
                &[&10100i32],
            )
            .await
            .expect("half row unmapped check")
            .get(0);
        assert!(!half_mapped, "ambiguous half row must not be confirmed");

        test_support::clear_test_volume_roster(HALF_VOLUME_ID);
    }
}
