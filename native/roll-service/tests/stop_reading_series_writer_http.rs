#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Writer-interaction regressions for stop-reading-series (#6744): the new
//! stop/resume writers race the sibling manual queue-exclusion writer under
//! the per-reader advisory lock, a later release sync must refuse the stopped
//! volume while still importing an unrelated one, and resume must retain a
//! pre-existing volume exclusion that no stop created.

#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;
use axum::http::StatusCode;
use serde_json::json;
use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_stop_and_manual_exclude_serialize_consistently() {
    let ctx = setup(
        "stoprace",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (_, _, b_user) = register_user(&ctx.state, "stoprace-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;

    // The sibling writer is the manual bulk queue exclusion: both writers
    // take the per-reader queue advisory lock before the thread row lock, so
    // they serialize in one order or the other with no deadlock and one
    // consistent final state either way.
    let stop = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions:stopReadingSeries",
                    &token,
                    &csrf,
                    Some(json!({"thread_id": BP})),
                ),
            )
            .await
        })
    };
    let manual = {
        let state = ctx.state.clone();
        let token = ctx.token.clone();
        let csrf = ctx.csrf.clone();
        tokio::spawn(async move {
            send(
                &state,
                authed(
                    "POST",
                    "/api/v2/queue-exclusions",
                    &token,
                    &csrf,
                    Some(json!({"thread_ids": [BP]})),
                ),
            )
            .await
        })
    };

    let (stop_result, manual_result) = tokio::join!(stop, manual);
    let (stop_status, stop_body) = stop_result.unwrap();
    let (manual_status, manual_body) = manual_result.unwrap();
    assert_eq!(stop_status, StatusCode::OK, "{stop_body:?}");
    assert_eq!(manual_status, StatusCode::OK, "{manual_body:?}");

    // Whichever writer won the lock, the end state is identical: BP excluded
    // with exactly one stop-created durable volume exclusion, its unread list
    // entries personally skipped, the completed historical thread untouched,
    // and UXM still active.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {BP}")
        )
        .await,
        vec!["excluded".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT provider || ':' || external_volume_id || ':' || origin_thread_id::text \
                 FROM collection_exclusions WHERE user_id = {}",
                ctx.user_id
            )
        )
        .await,
        vec![format!("comicvine:156647:{BP}")]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM custom_cbl_entries \
                 WHERE list_id = {LIST} AND skipped AND issue_id BETWEEN {} AND {}",
                bp_issue(13),
                bp_issue(23)
            )
        )
        .await,
        vec!["11".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id IN ({HIST}, {UXM}) ORDER BY id")
        )
        .await,
        vec!["active".to_string(), "completed".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_after_stop_refuses_excluded_volume_and_imports_unrelated() {
    let ctx = setup(
        "stoprelease",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (_, _, b_user) = register_user(&ctx.state, "stoprelease-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;
    // Release sources for the stopped volume (BP thread) and the unrelated
    // Priest Black Panther volume, under one plan owned by the reader.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO continuity_plans (id, user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
             VALUES (6745901, {}, 'Ultimate release watch', 'informational', '[]'::json, '[]'::json, NOW(), NOW());\
             INSERT INTO reading_plan_release_sources (id, plan_id, thread_id, external_identity_id, enabled, created_at, updated_at) VALUES \
             (6745902, 6745901, {BP}, 6744201, true, NOW(), NOW()),\
             (6745903, 6745901, {PRIEST}, 6744208, true, NOW(), NOW());",
            ctx.user_id
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    // Drive the real release-sync guard with a mock roster: BP #25 exists in
    // the newly released roster for the stopped volume, Priest #4 for the
    // unrelated volume. The guard reads the mock roster from the process
    // environment; restore the previous value immediately after the call.
    let previous = std::env::var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON").ok();
    std::env::set_var(
        "RUST_ROLL_SYNC_MOCK_ROSTER_JSON",
        json!({
            "156647": [{"id": "900001", "issue_number": "25", "store_date": "2026-12-01"}],
            "999001": [{"id": "900002", "issue_number": "4", "store_date": "2026-12-01"}]
        })
        .to_string(),
    );
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-plan-sync/runs",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"as_of": "2026-12-12T00:00:00Z"})),
        ),
    )
    .await;
    match previous {
        Some(value) => std::env::set_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON", value),
        None => std::env::remove_var("RUST_ROLL_SYNC_MOCK_ROSTER_JSON"),
    }

    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["result"]["excluded_sources"], 1, "{body:?}");
    assert_eq!(body["result"]["created_issues"], 1, "{body:?}");
    // The stopped volume gained no issue; the unrelated volume imported #4.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT count(*)::text FROM issues WHERE thread_id = {BP}")
        )
        .await,
        vec!["24".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM issues WHERE thread_id = {PRIEST} AND issue_number = '4'"
            )
        )
        .await,
        vec!["1".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_retains_pre_existing_volume_exclusion_it_did_not_create() {
    let ctx = setup(
        "stoppreexisting",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (_, _, b_user) = register_user(&ctx.state, "stoppreexisting-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;
    // A durable volume exclusion recorded before stop-reading existed (no
    // origin thread), equivalent to the legacy Absolute Green Lantern row.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO collection_exclusions (id, user_id, provider, external_volume_id, created_at) \
             VALUES (6745950, {}, 'comicvine', '156647', NOW());",
            ctx.user_id
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["already_stopped"], true);
    assert_eq!(body["collection_exclusion_id"], 6745950);

    // Resume restores the thread but must not delete the pre-existing row:
    // no stop created it, so deleting it would silently undo a durable
    // exclusion recorded through another path.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:resumeReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume_exclusion_retained"], true, "{body:?}");
    assert!(
        !body["removed_scopes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|scope| scope == "volume"),
        "{body:?}"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM collection_exclusions \
                 WHERE user_id = {} AND provider = 'comicvine' AND external_volume_id = '156647'",
                ctx.user_id
            )
        )
        .await,
        vec!["1".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {BP}")
        )
        .await,
        vec!["active".to_string()]
    );
}
