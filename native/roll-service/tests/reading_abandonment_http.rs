#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for Reading List abandonment (#6745).
//!
//! Synthetic Authority-shaped fixture: 18 threads, 147 unread issues, 127
//! unread list entries, 20 historical Authority reads and completed Planetary.
//! No production identifiers or owner data are used.

mod reading_abandonment_support;

use reading_abandonment_support::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

fn series_for(preview: &Value, thread_id: i32) -> Option<&Value> {
    preview["series"]
        .as_array()
        .unwrap()
        .iter()
        .find(|series| series["thread_id"].as_i64() == Some(thread_id as i64))
}

fn list_for(preview: &Value, list_id: i32) -> Option<&Value> {
    preview["affected_personal_lists"]
        .as_array()
        .unwrap()
        .iter()
        .find(|list| list["id"].as_i64() == Some(list_id as i64))
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_reading_list_is_not_found() {
    let ctx = setup("rab404").await;
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-lists/2147483647/abandonment-previews",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NOT_FOUND, "{body:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn whole_list_abandonment_is_exact_idempotent_and_reversible() {
    let ctx = setup("rab").await;
    let fx = seed_authority(&ctx).await;
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO events (type, rating, thread_id, issue_id, user_id, timestamp) \
             VALUES ('rate', 9.5, $1, $2, $3, NOW())",
            &[
                &fx.authority_thread,
                &fx.authority_read_issues[0],
                &ctx.user_id,
            ],
        )
        .await
        .unwrap();
    let shared_entry_position: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT position FROM custom_cbl_entries WHERE list_id = $1",
            &[&fx.shared_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(shared_entry_position, 1);
    let history_issue_ids: Vec<i32> = fx
        .authority_read_issues
        .iter()
        .chain(&fx.planetary_read_issues)
        .copied()
        .collect();
    let source_entries_before = source_entry_rows(&ctx, fx.list_id).await;
    let history_before = issue_history_rows(&ctx, &history_issue_ids).await;
    let events_before = event_rows(&ctx).await;
    let path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);

    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{preview:?}");
    assert_eq!(
        preview["unread_issue_count"], fx.unread_issue_count,
        "{preview:?}"
    );
    assert_eq!(preview["affected_series_count"], 17, "{preview:?}");
    assert_eq!(preview["whole_series_count"], 16, "{preview:?}");
    assert_eq!(preview["issue_scoped_count"], 1, "{preview:?}");
    assert_eq!(preview["protected_series_count"], 1, "{preview:?}");
    assert_eq!(preview["protected_issue_count"], 1, "{preview:?}");
    let authority = series_for(&preview, fx.authority_thread).expect("authority series");
    assert_eq!(authority["scope"], "series", "{authority:?}");
    assert!(!authority["protected"].as_bool().unwrap());
    let shared = series_for(&preview, fx.shared_thread).expect("shared series");
    assert_eq!(shared["scope"], "issue", "{shared:?}");
    assert!(shared["protected"].as_bool().unwrap());
    assert_eq!(shared["shared_commitments"][0]["id"], fx.shared_list_id);
    assert!(series_for(&preview, fx.planetary_thread).is_none());
    assert!(list_for(&preview, fx.list_id).unwrap()["is_source"]
        .as_bool()
        .unwrap());
    assert_eq!(
        list_for(&preview, fx.shared_list_id).unwrap()["shared_issue_count"],
        1
    );
    let scope_hash = preview["scope_hash"].as_str().unwrap().to_owned();

    // Stale optimistic token is refused before any write.
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": "stale"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::CONFLICT, "{body:?}");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        0
    );

    let commit_body = json!({"mode": "whole_list", "expected_scope_hash": scope_hash});
    let (status, operation) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(commit_body.clone()),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{operation:?}");
    let operation_id = operation["id"].as_i64().unwrap() as i32;
    assert!(!operation["idempotent"].as_bool().unwrap());
    assert_eq!(
        operation["excluded_thread_ids"].as_array().unwrap().len(),
        16
    );
    assert_eq!(operation["excluded_issue_ids"].as_array().unwrap().len(), 8);
    assert_eq!(
        operation["skipped_entry_ids"].as_array().unwrap().len() as i32,
        fx.unread_entry_count
    );
    assert!(operation["queue_exclusion_group_id"].is_i64());
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM queue_exclusion_groups WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        1
    );

    // Retry is a durable replay: same operation, no duplicate group or rows.
    let (status, replay) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(commit_body),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{replay:?}");
    assert_eq!(replay["id"].as_i64().unwrap() as i32, operation_id);
    assert!(replay["idempotent"].as_bool().unwrap());
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM queue_exclusion_groups WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        1
    );

    // Historical reads, completed Planetary and the shared commitment survive.
    for issue in &fx.authority_read_issues {
        assert_eq!(issue_status(&ctx, *issue).await, "read");
    }
    for issue in &fx.planetary_read_issues {
        assert_eq!(issue_status(&ctx, *issue).await, "read");
    }
    let planetary_status: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status FROM threads WHERE id = $1",
            &[&fx.planetary_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(planetary_status, "completed");
    let shared_thread_status: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status FROM threads WHERE id = $1",
            &[&fx.shared_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(shared_thread_status, "active");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM collection_exclusions WHERE user_id = $1 AND thread_id = $2",
            &[&ctx.user_id, &fx.authority_thread],
        )
        .await,
        1
    );

    // The surviving source list keeps its exact prior order and entry ids:
    // commit only flips `skipped` on the entries it recorded, nothing reorders.
    let skipped_ids: BTreeSet<i32> = operation["skipped_entry_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(skipped_ids.len() as i32, fx.unread_entry_count);
    let entries_after_commit = source_entry_rows(&ctx, fx.list_id).await;
    assert_eq!(entries_after_commit.len(), source_entries_before.len());
    for (before, after) in source_entries_before.iter().zip(&entries_after_commit) {
        assert_eq!(
            (after.0, after.1, after.2, after.3.as_str()),
            (before.0, before.1, before.2, before.3.as_str()),
            "commit changed source entry identity or order: {before:?} -> {after:?}"
        );
        assert_eq!(
            after.4,
            skipped_ids.contains(&after.0),
            "unexpected skip state for {after:?}"
        );
    }
    // History of abandoned and surviving series is byte-for-byte unchanged.
    assert_eq!(
        issue_history_rows(&ctx, &history_issue_ids).await,
        history_before
    );
    assert_eq!(event_rows(&ctx).await, events_before);
    assert_eq!(
        events_before,
        vec![(
            "rate".to_string(),
            Some(9.5),
            Some(fx.authority_thread),
            Some(fx.authority_read_issues[0]),
            ctx.user_id,
        )]
    );

    // A later release import into the abandoned series stays excluded.
    let late_issue = insert_issue(&ctx, fx.authority_thread, 999, "unread").await;
    assert_eq!(issue_status(&ctx, late_issue).await, "unread");
    let thread_status: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status FROM threads WHERE id = $1",
            &[&fx.authority_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(thread_status, "excluded");

    // Future-only restore: participation returns, history is untouched.
    let restore_path = format!(
        "/api/v2/reading-lists/{}/abandonments/{operation_id}",
        fx.list_id
    );
    let (status, restored) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{restored:?}");
    assert_eq!(restored["status"], "restored");
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1 AND skipped",
            &[&fx.list_id],
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM collection_exclusions WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        0
    );
    for issue in &fx.authority_read_issues {
        assert_eq!(issue_status(&ctx, *issue).await, "read");
    }
    assert_eq!(issue_status(&ctx, late_issue).await, "unread");
    // Restore returns the full source-list participation exactly and leaves
    // history and the recorded rating untouched.
    assert_eq!(
        source_entry_rows(&ctx, fx.list_id).await,
        source_entries_before
    );
    assert_eq!(
        issue_history_rows(&ctx, &history_issue_ids).await,
        history_before
    );
    assert_eq!(event_rows(&ctx).await, events_before);
    assert_eq!(
        events_before,
        vec![(
            "rate".to_string(),
            Some(9.5),
            Some(fx.authority_thread),
            Some(fx.authority_read_issues[0]),
            ctx.user_id,
        )]
    );
    let shared_entry_position_after: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT position FROM custom_cbl_entries WHERE list_id = $1",
            &[&fx.shared_list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(shared_entry_position_after, 1);
    let (status, replay) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{replay:?}");
    assert!(replay["idempotent"].as_bool().unwrap());

    // Already bulk-removed Queue state is idempotent: no reactivation and no
    // duplicate exclusion group or records when the abandonment is repeated.
    let original_group_id = operation["queue_exclusion_group_id"].as_i64().unwrap();
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "UPDATE threads SET status = 'excluded', queue_position = 0, \
                    queue_exclusion_group_id = $2 WHERE id = $1",
            &[&fx.authority_thread, &(original_group_id as i32)],
        )
        .await
        .unwrap();
    let (status, repeated) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{repeated:?}");
    assert_ne!(repeated["id"].as_i64().unwrap(), operation_id as i64);
    assert_eq!(
        repeated["queue_exclusion_group_id"].as_i64().unwrap(),
        original_group_id
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM queue_exclusion_groups WHERE user_id = $1",
            &[&ctx.user_id]
        )
        .await,
        1
    );
    let authority_status: String = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT status FROM threads WHERE id = $1",
            &[&fx.authority_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(authority_status, "excluded");
    let (status, _) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK);
}

/// #6509: abandonment protection comes from canonical Reading Lists only;
/// a legacy Plan snapshot/bridge alone never protects a series scope.
#[tokio::test(flavor = "multi_thread")]
async fn legacy_plan_membership_does_not_protect_abandonment_scope_6509() {
    let ctx = setup("rab6509").await;
    let list_id = insert_list(&ctx, ctx.user_id, "Abandon target", "strict").await;
    let shared_thread = insert_thread(&ctx, ctx.user_id, "Shared series", "active", 1).await;
    let shared_issue = insert_issue(&ctx, shared_thread, 1, "unread").await;
    insert_entry(&ctx, list_id, shared_issue, 1, false, "none").await;
    // A legacy Plan referencing the same issue protects nothing (#6509).
    let plan_id: i32 = ctx
        .state
        .pool
        .get()
        .await
        .unwrap()
        .query_one(
            "INSERT INTO continuity_plans (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at)
             VALUES ($1, 'Legacy shield', 'informational', '[]'::json, '[]'::json, now(), now()) RETURNING id",
            &[&ctx.user_id],
        )
        .await
        .unwrap()
        .get(0);
    ctx.state
        .pool
        .get()
        .await
        .unwrap()
        .execute(
            "INSERT INTO reading_plan_issues (plan_id, occurrence_id, issue_id, lane_id, display_position, label)
             VALUES ($1, 'occ-6509-abandon', $2, 'main', 0, 'Legacy membership')",
            &[&plan_id, &shared_issue],
        )
        .await
        .unwrap();

    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &format!("/api/v2/reading-lists/{list_id}/abandonment-previews"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{preview:?}");
    let series = series_for(&preview, shared_thread).expect("series scope");
    assert_eq!(series["scope"], "series", "{preview:?}");
    assert!(
        !series["protected"]
            .as_bool()
            .unwrap_or(false),
        "legacy plan must not protect: {series:?}"
    );
    let shared_kinds: Vec<&str> = series["shared_commitments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["kind"].as_str())
        .collect();
    assert!(
        !shared_kinds.contains(&"reading_plan"),
        "legacy plan commitment must be absent: {series:?}"
    );
}
