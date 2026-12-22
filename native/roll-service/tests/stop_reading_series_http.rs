#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Main HTTP regression for transactional stop-reading-series (#6744): the
//! Ultimate Black Panther walkthrough from the issue.

#[path = "stop_reading_series/support.rs"]
#[allow(dead_code)]
mod support;
use axum::http::StatusCode;
use serde_json::json;
use support::*;

async fn eligibility(ctx: &Ctx, thread_id: i32) -> (bool, Vec<i32>) {
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            &format!("/api/v2/threads/{thread_id}/eligibility"),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let blocked_by = body["blocking_dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|dep| dep["issue_id"].as_i64().map(|id| id as i32))
        .collect();
    (body["is_blocked"].as_bool().unwrap(), blocked_by)
}

async fn history_snapshot(ctx: &Ctx) -> Vec<String> {
    let user = ctx.user_id;
    let mut out = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || '|' || type || '|' || COALESCE(issue_id::text,'') || '|' || \
             COALESCE(thread_id::text,'') || '|' || COALESCE(rating::text,'') \
             FROM events WHERE user_id = {user} ORDER BY id"
        ),
    )
    .await;
    out.extend(
        texts(
            &ctx.state,
            &format!(
                "SELECT id::text || '|' || status || '|' || (read_at IS NOT NULL)::text \
                 FROM issues WHERE thread_id IN ({BP}, {HIST}) ORDER BY id"
            ),
        )
        .await,
    );
    out.extend(
        texts(
            &ctx.state,
            "SELECT id::text || '|' || source_issue_id::text || '|' || target_issue_id::text || '|' || \
             COALESCE(origin,'') || '|' || COALESCE(classification,'') || '|' || COALESCE(provenance,'') || '|' || COALESCE(note,'') \
             FROM dependencies ORDER BY id",
        )
        .await,
    );
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_reading_series_bypasses_bp_and_preserves_everything_else() {
    let ctx = setup(
        "stopseries",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (b_token, b_csrf, b_user) = register_user(&ctx.state, "stopseries-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;

    let history_before = history_snapshot(&ctx).await;
    let list_order_before = texts(
        &ctx.state,
        &format!("SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} ORDER BY position"),
    )
    .await;

    // Before stopping, UXM #13 is blocked solely by BP #13.
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked);
    assert!(by.contains(&bp_issue(13)), "blocked by: {by:?}");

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
    assert_eq!(body["scope"], "volume");
    assert_eq!(body["provider"], "comicvine");
    assert_eq!(body["external_volume_id"], "156647");
    assert_eq!(body["already_stopped"], false);
    assert_eq!(ids(&body, "affected_thread_ids"), vec![BP, HIST]);
    assert_eq!(ids(&body, "excluded_thread_ids"), vec![BP]);
    assert_eq!(
        ids(&body, "abandoned_issue_ids"),
        (13..=24).map(bp_issue).collect::<Vec<_>>()
    );
    assert_eq!(ids(&body, "affected_list_ids"), vec![LIST]);
    assert_eq!(body["newly_skipped_entry_count"], 11);
    assert_eq!(
        ids(&body, "bypassed_prerequisite_ids"),
        vec![6745701, 6745702, 6745703, 6745704, 6745705, 6745706, 6745707]
    );
    let exclusion_id = body["collection_exclusion_id"].as_i64().unwrap();

    // Durable volume row exists in the release-guard-parseable form; history,
    // dependency rows and list order are byte-identical.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT id::text FROM collection_exclusions WHERE user_id = {} AND provider = 'comicvine' AND external_volume_id = '156647'", ctx.user_id)
        )
        .await,
        vec![exclusion_id.to_string()]
    );
    assert_eq!(history_snapshot(&ctx).await, history_before);
    let list_order_after = texts(
        &ctx.state,
        &format!("SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} ORDER BY position"),
    )
    .await;
    assert_eq!(list_order_after, list_order_before);
    let skipped = texts(
        &ctx.state,
        &format!(
            "SELECT issue_id::text FROM custom_cbl_entries WHERE list_id = {LIST} AND skipped ORDER BY position"
        ),
    )
    .await;
    assert_eq!(
        skipped,
        (13..=23)
            .map(|n| bp_issue(n).to_string())
            .collect::<Vec<_>>()
    );

    // Queue: BP out and renumbered, completed historical thread untouched,
    // unrelated Priest Black Panther and reader B untouched.
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status || ':' || queue_position::text FROM threads WHERE id = {BP}")
        )
        .await,
        vec!["excluded:0".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {HIST}")
        )
        .await,
        vec!["completed".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {B_BP}")
        )
        .await,
        vec!["active".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT count(*)::text FROM collection_exclusions WHERE user_id = {b_user}")
        )
        .await,
        vec!["0".to_string()]
    );
    let (status, body) = send(
        &ctx.state,
        authed(
            "GET",
            "/api/v2/threads?page_size=50",
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    let active: Vec<i32> = body["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap() as i32)
        .collect();
    assert!(!active.contains(&BP), "{active:?}");
    assert!(
        active.contains(&PRIEST) && active.contains(&UXM),
        "{active:?}"
    );

    // Bypass semantics: no remaining issue waits on a dropped BP issue.
    // Incoming ordering is retained (UXM waits on Ultimates #17), and
    // Endgame keeps its genuine USM prerequisite.
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked, "UXM must retain incoming Ultimates17 ordering");
    assert_eq!(by, vec![ult_issue(17)], "{by:?}");
    // USM/UW/Two Years sit after Ultimates #17 in the list and reached it
    // through the dropped BP chain, so they keep that ordering and only that.
    for thread in [USM, UW, TWO] {
        let (blocked, by) = eligibility(&ctx, thread).await;
        assert!(blocked, "{thread} must keep Ultimates17 ordering");
        assert_eq!(by, vec![ult_issue(17)], "{thread}: {by:?}");
    }
    let (blocked, by) = eligibility(&ctx, END).await;
    assert!(blocked);
    assert!(
        by.contains(&usm_issue(21)) && !by.contains(&bp_issue(24)),
        "{by:?}"
    );
    let (blocked, _) = eligibility(&ctx, PRIEST).await;
    assert!(!blocked);

    // Idempotent repeat: same scope, no new transitions or skips.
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
    assert_eq!(body["collection_exclusion_id"], exclusion_id);
    assert!(ids(&body, "excluded_thread_ids").is_empty());
    assert_eq!(body["newly_skipped_entry_count"], 0);
    assert_eq!(history_snapshot(&ctx).await, history_before);

    // Reader B is unaffected by A's stop and cannot stop A's thread.
    let (status, _) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:stopReadingSeries",
            &b_token,
            &b_csrf,
            Some(json!({"thread_id": BP})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Resume restores only BP, removes only its volume row, and preserves
    // the personal list skips exactly as recorded.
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
    assert_eq!(body["removed_scopes"], json!(["volume"]));
    assert_eq!(body["volume_exclusion_retained"], false);
    assert_eq!(body["list_skips_preserved"], true);
    assert_eq!(ids(&body, "restored_thread_ids"), vec![BP]);
    assert_eq!(history_snapshot(&ctx).await, history_before);
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status || ':' || queue_position::text FROM threads WHERE id = {BP}")
        )
        .await,
        vec!["active:1".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM collection_exclusions WHERE user_id = {}",
                ctx.user_id
            )
        )
        .await,
        vec!["0".to_string()]
    );
    let (blocked, by) = eligibility(&ctx, UXM).await;
    assert!(blocked && by.contains(&bp_issue(13)), "{by:?}");
}

const SIB: i32 = 674411;
const SIB_ISSUE_1: i32 = 6745801;
const SIB_ISSUE_2: i32 = 6745802;

#[tokio::test(flavor = "multi_thread")]
async fn resume_retains_shared_volume_exclusion_until_last_sibling_resumes() {
    let ctx = setup(
        "stopsharedresume",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let (_, _, b_user) = register_user(&ctx.state, "stopsharedresume-reader-b").await;
    seed_ultimate_fixture(&ctx, b_user).await;
    // Same-volume sibling owned by the same user: one stop call with volume
    // scope excludes both threads.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at, total_issues) VALUES \
             ({SIB}, {user}, 'Ultimate Black Panther Returns', 2, 9, 'active', NOW(), 2);\
             INSERT INTO thread_external_series_mappings (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at) VALUES \
             (6745803, {SIB}, 6744201, 'confirmed', 'fixture', NOW(), NOW());\
             INSERT INTO issues (id, thread_id, issue_number, status, position, created_at) VALUES \
             ({SIB_ISSUE_1}, {SIB}, '1', 'unread', 1, NOW()),\
             ({SIB_ISSUE_2}, {SIB}, '2', 'unread', 2, NOW());",
            user = ctx.user_id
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
    assert_eq!(ids(&body, "excluded_thread_ids"), vec![BP, SIB]);

    // Resuming the requested thread restores only it and keeps the shared
    // volume row: the sibling must not silently reappear in Roll/reimport.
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
    assert_eq!(body["volume_exclusion_retained"], true);
    assert!(!ids(&body, "restored_thread_ids").contains(&SIB));
    assert_eq!(ids(&body, "restored_thread_ids"), vec![BP]);
    assert!(!body["removed_scopes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|scope| scope == "volume"));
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
            &format!("SELECT status FROM threads WHERE id = {SIB}")
        )
        .await,
        vec!["excluded".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {BP}")
        )
        .await,
        vec!["active".to_string()]
    );

    // Resuming the last excluded sibling drops the shared volume row.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions:resumeReadingSeries",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_id": SIB})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["volume_exclusion_retained"], false);
    assert_eq!(body["removed_scopes"], json!(["volume"]));
    assert_eq!(ids(&body, "restored_thread_ids"), vec![SIB]);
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
        vec!["0".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!("SELECT status FROM threads WHERE id = {SIB}")
        )
        .await,
        vec!["active".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_places_the_series_at_the_front_of_the_queue() {
    let ctx = setup(
        "restorefront",
        comicpile_roll_service::test_support::database_url().await,
    )
    .await;
    let user = ctx.user_id;
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at) VALUES \
             (774601,{user},'First',3,1,'active',NOW()),\
             (774602,{user},'Middle',3,2,'active',NOW()),\
             (774603,{user},'Last',3,3,'active',NOW());"
        ),
    )
    .await;

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [774602]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");

    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/queue-exclusions/restore",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"thread_ids": [774602]})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(ids(&body, "restored_thread_ids"), vec![774602]);

    let order = texts(
        &ctx.state,
        &format!(
            "SELECT id::text || ':' || queue_position::text FROM threads \
             WHERE user_id = {user} AND status = 'active' ORDER BY queue_position, id"
        ),
    )
    .await;
    assert_eq!(
        order,
        vec!["774602:1", "774601:2", "774603:3"],
        "restored thread takes queue position 1 and shifts the rest down"
    );
}
