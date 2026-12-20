#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regression for #7240: whole-list End discards an unstarted
//! personal CBL adoption instead of creating a reversible stop. Started
//! adoptions keep the reversible-stop path. Synthetic only.

mod reading_abandonment_support;

use reading_abandonment_support::*;
use serde_json::json;

async fn setup(prefix: &str) -> Ctx {
    let url = comicpile_roll_service::test_support::database_url().await;
    setup_with_url(prefix, url).await
}

struct AdoptionSeed {
    list_id: i32,
    adoption_id: i32,
    source_list_id: i32,
    thread_id: i32,
    issue_id: i32,
    entry_id: i32,
}

/// Seeds a personal shared-CBL adoption (list + entry + adoption + source link +
/// receipt) with created_artifacts pointing at the adoption-created issue/thread.
async fn seed_personal_adoption(ctx: &Ctx, prefix: &str, issue_status: &str) -> AdoptionSeed {
    let thread_id = insert_thread(ctx, ctx.user_id, &format!("{prefix}-thread"), "active", 1).await;
    let issue_id = insert_issue(ctx, thread_id, 1, issue_status).await;
    let list_id = insert_list(ctx, ctx.user_id, &format!("{prefix}-list"), "loose").await;
    let entry_id = insert_entry(ctx, list_id, issue_id, 1, false, "none").await;

    let conn = ctx.state.pool.get().await.unwrap();
    let definition_id: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definitions \
                 (definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id) \
             VALUES ($1, $2, 'loose', $3, $4) RETURNING id",
            &[
                &format!("{prefix}-def-key"),
                &format!("{prefix}-def"),
                &ctx.user_id,
                &list_id,
            ],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_id: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definition_adoptions \
                 (definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1, $2, $3, NOW()) RETURNING id",
            &[&definition_id, &ctx.user_id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    let source_id: i32 = conn
        .query_one(
            "INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at) \
             VALUES ($1, $2, NOW(), NOW(), NOW()) RETURNING id",
            &[&format!("{prefix}-repo"), &format!("{prefix}-rev")],
        )
        .await
        .unwrap()
        .get(0);
    let source_list_id: i32 = conn
        .query_one(
            "INSERT INTO cbl_source_lists \
                 (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) \
             VALUES ($1, $2, $3, 0, $4, $5, TRUE, NOW(), NOW()) RETURNING id",
            &[
                &source_id,
                &format!("{prefix}/list.cbl"),
                &format!("{prefix}-source"),
                &format!("{prefix}-hash"),
                &format!("{prefix}-rev"),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_source_links \
             (user_id, custom_cbl_list_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, NOW(), NOW())",
        &[
            &ctx.user_id,
            &list_id,
            &source_list_id,
            &format!("{prefix}-rev"),
            &format!("{prefix}-hash"),
        ],
    )
    .await
    .unwrap();
    let plan_id: i32 = conn
        .query_one(
            "INSERT INTO continuity_plans (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
             VALUES ($1, $2, 'informational', '[]'::json, '[]'::json, NOW(), NOW()) RETURNING id",
            &[&ctx.user_id, &format!("{prefix}-plan")],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO cbl_adoption_receipts \
             (user_id, cbl_source_list_id, plan_id, request_fingerprint, created_at, response_json) \
         VALUES ($1, $2, $3, $4, NOW(), $5::jsonb)",
        &[
            &ctx.user_id,
            &source_list_id,
            &plan_id,
            &format!("{prefix}-fp"),
            &json!({"selections":{"created_artifacts":{"issue_ids":[issue_id],"thread_ids":[thread_id]}}}),
        ],
    )
    .await
    .unwrap();
    // Old reversible-stop payload that discard must clean up.
    let group_id: i32 = conn
        .query_one(
            "INSERT INTO queue_exclusion_groups (user_id, source_kind, source_id, source_name) \
             VALUES ($1, 'reading_list', $2, $3) RETURNING id",
            &[&ctx.user_id, &list_id, &format!("{prefix}-group")],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "UPDATE threads SET queue_exclusion_group_id = $1 WHERE id = $2 AND user_id = $3",
        &[&group_id, &thread_id, &ctx.user_id],
    )
    .await
    .unwrap();
    let op_id: i32 = conn
        .query_one(
            "INSERT INTO reading_abandonment_operations \
                 (user_id, list_id, mode, anchor_issue_id, status, scope_hash, queue_exclusion_group_id, preview, created_at) \
             VALUES ($1, $2, 'whole_list', NULL, 'committed', $3, $4, '{}'::jsonb, NOW()) RETURNING id",
            &[&ctx.user_id, &list_id, &format!("{prefix}-old-scope"), &group_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO reading_abandonment_entries (operation_id, entry_id) VALUES ($1, $2)",
        &[&op_id, &entry_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO reading_abandonment_targets \
             (operation_id, thread_id, issue_id, scope, collection_exclusion_id, was_active_queue) \
         VALUES ($1, $2, NULL, 'series', NULL, false)",
        &[&op_id, &thread_id],
    )
    .await
    .unwrap();

    AdoptionSeed {
        list_id,
        adoption_id,
        source_list_id,
        thread_id,
        issue_id,
        entry_id,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unstarted_personal_adoption_discards_and_started_adoption_keeps_reversible_stop() {
    let ctx = setup("rab7240").await;
    let unstarted = seed_personal_adoption(&ctx, "unstarted", "unread").await;
    let started = seed_personal_adoption(&ctx, "started", "read").await;
    let other = foreign_user(&ctx).await;
    let other_ctx = CtxRef {
        state: &ctx.state,
        user_id: other.2,
    };
    let other_seed = seed_personal_adoption_for(&other_ctx, "other").await;

    // (i) unstarted adoption: preview reports discard, commit discards.
    let preview_path = format!(
        "/api/v2/reading-lists/{}/abandonment-previews",
        unstarted.list_id
    );
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{preview:?}");
    assert_eq!(preview["discards_unstarted_adoption"], true, "{preview:?}");
    let scope_hash = preview["scope_hash"].as_str().unwrap().to_string();

    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", unstarted.list_id);
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": scope_hash})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NO_CONTENT, "{body:?}");

    // Adoption/list removed from Following/list.
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM custom_cbl_lists WHERE id = $1", &[&unstarted.list_id]).await,
        0
    );
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM custom_cbl_entries WHERE list_id = $1", &[&unstarted.list_id]).await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&unstarted.adoption_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_source_links WHERE user_id = $1 AND custom_cbl_list_id = $2 AND cbl_source_list_id = $3",
            &[&ctx.user_id, &unstarted.list_id, &unstarted.source_list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM cbl_adoption_receipts WHERE user_id = $1 AND cbl_source_list_id = $2",
            &[&ctx.user_id, &unstarted.source_list_id]
        )
        .await,
        0
    );
    // Old abandonment payload and list-owned queue group cleaned.
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_operations WHERE user_id = $1 AND list_id = $2",
            &[&ctx.user_id, &unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_entries WHERE operation_id IN (SELECT id FROM reading_abandonment_operations WHERE list_id = $1)",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM reading_abandonment_targets WHERE operation_id IN (SELECT id FROM reading_abandonment_operations WHERE list_id = $1)",
            &[&unstarted.list_id]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM queue_exclusion_groups WHERE user_id = $1 AND source_kind = 'reading_list' AND source_id = $2",
            &[&ctx.user_id, &unstarted.list_id]
        )
        .await,
        0
    );
    // Created unread issue/thread removed (proven by receipt, no other refs).
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM issues WHERE id = $1", &[&unstarted.issue_id]).await,
        0
    );
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM threads WHERE id = $1", &[&unstarted.thread_id]).await,
        0
    );

    // Retry after successful discard: list is gone => 404 (production
    // semantics; load_list returns NotFound). This pins the observed behavior.
    let (status, body) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": preview["scope_hash"]})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::NOT_FOUND, "{body:?}");

    // (ii) started/in-progress adoption: NOT discarded. Preview reports no
    // discard (started = issue status 'read' makes load_unstarted_adoption_discard
    // return None). Commit takes reversible-stop path and returns 200 with an
    // operation; adoption/list remain.
    let started_preview_path = format!(
        "/api/v2/reading-lists/{}/abandonment-previews",
        started.list_id
    );
    let (status, started_preview) = send(
        &ctx.state,
        authed(
            "POST",
            &started_preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list"})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{started_preview:?}");
    assert_eq!(
        started_preview["discards_unstarted_adoption"], false,
        "{started_preview:?}"
    );
    let started_commit_path = format!("/api/v2/reading-lists/{}/abandonments", started.list_id);
    let (status, started_body) = send(
        &ctx.state,
        authed(
            "POST",
            &started_commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"mode": "whole_list", "expected_scope_hash": started_preview["scope_hash"]})),
        ),
    )
    .await;
    assert_eq!(status, axum::http::StatusCode::OK, "{started_body:?}");
    assert!(started_body["id"].as_i64().is_some(), "{started_body:?}");
    assert_eq!(started_body["status"], "committed", "{started_body:?}");
    // Started adoption/list untouched by discard (still present).
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM custom_cbl_lists WHERE id = $1", &[&started.list_id]).await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&started.adoption_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM custom_cbl_source_links WHERE user_id = $1 AND custom_cbl_list_id = $2",
            &[&ctx.user_id, &started.list_id]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM cbl_adoption_receipts WHERE user_id = $1 AND cbl_source_list_id = $2",
            &[&ctx.user_id, &started.source_list_id]
        )
        .await,
        1
    );

    // Other reader's adoption unaffected.
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM custom_cbl_lists WHERE id = $1", &[&other_seed.list_id]).await,
        1
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM global_cbl_definition_adoptions WHERE id = $1",
            &[&other_seed.adoption_id]
        )
        .await,
        1
    );
}

/// Minimal ref for seeding another user's adoption with the same state pool.
struct CtxRef<'a> {
    state: &'a std::sync::Arc<comicpile_roll_service::AppState>,
    user_id: i32,
}

async fn seed_personal_adoption_for(ctx: &CtxRef<'_>, prefix: &str) -> AdoptionSeed {
    let conn = ctx.state.pool.get().await.unwrap();
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (user_id, title, issues_remaining, queue_position, status, created_at) \
             VALUES ($1, $2, 0, 1, 'active', NOW()) RETURNING id",
            &[&ctx.user_id, &format!("{prefix}-thread")],
        )
        .await
        .unwrap()
        .get(0);
    let issue_id: i32 = conn
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, read_at, created_at) \
             VALUES ($1, '1', 1, 'unread', NULL, NOW()) RETURNING id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let list_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_lists (user_id, name, mode, created_at, updated_at) \
             VALUES ($1, $2, 'loose', NOW(), NOW()) RETURNING id",
            &[&ctx.user_id, &format!("{prefix}-list")],
        )
        .await
        .unwrap()
        .get(0);
    let entry_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at, skipped, gate) \
             VALUES ($1, $2, 1, NOW(), false, 'none') RETURNING id",
            &[&list_id, &issue_id],
        )
        .await
        .unwrap()
        .get(0);
    let definition_id: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definitions \
                 (definition_key, name, mode, authority_user_id, authority_custom_cbl_list_id) \
             VALUES ($1, $2, 'loose', $3, $4) RETURNING id",
            &[
                &format!("{prefix}-def-key"),
                &format!("{prefix}-def"),
                &ctx.user_id,
                &list_id,
            ],
        )
        .await
        .unwrap()
        .get(0);
    let adoption_id: i32 = conn
        .query_one(
            "INSERT INTO global_cbl_definition_adoptions \
                 (definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1, $2, $3, NOW()) RETURNING id",
            &[&definition_id, &ctx.user_id, &list_id],
        )
        .await
        .unwrap()
        .get(0);
    let source_id: i32 = conn
        .query_one(
            "INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at) \
             VALUES ($1, $2, NOW(), NOW(), NOW()) RETURNING id",
            &[&format!("{prefix}-repo"), &format!("{prefix}-rev")],
        )
        .await
        .unwrap()
        .get(0);
    let source_list_id: i32 = conn
        .query_one(
            "INSERT INTO cbl_source_lists \
                 (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at) \
             VALUES ($1, $2, $3, 0, $4, $5, TRUE, NOW(), NOW()) RETURNING id",
            &[
                &source_id,
                &format!("{prefix}/list.cbl"),
                &format!("{prefix}-source"),
                &format!("{prefix}-hash"),
                &format!("{prefix}-rev"),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO custom_cbl_source_links \
             (user_id, custom_cbl_list_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, NOW(), NOW())",
        &[
            &ctx.user_id,
            &list_id,
            &source_list_id,
            &format!("{prefix}-rev"),
            &format!("{prefix}-hash"),
        ],
    )
    .await
    .unwrap();
    let plan_id: i32 = conn
        .query_one(
            "INSERT INTO continuity_plans (user_id, name, ordering_mode, nodes_json, lanes_json, created_at, updated_at) \
             VALUES ($1, $2, 'informational', '[]'::json, '[]'::json, NOW(), NOW()) RETURNING id",
            &[&ctx.user_id, &format!("{prefix}-plan")],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO cbl_adoption_receipts \
             (user_id, cbl_source_list_id, plan_id, request_fingerprint, created_at, response_json) \
         VALUES ($1, $2, $3, $4, NOW(), $5::jsonb)",
        &[
            &ctx.user_id,
            &source_list_id,
            &plan_id,
            &format!("{prefix}-fp"),
            &json!({"selections":{"created_artifacts":{"issue_ids":[issue_id],"thread_ids":[thread_id]}}}),
        ],
    )
    .await
    .unwrap();
    AdoptionSeed {
        list_id,
        adoption_id,
        source_list_id,
        thread_id,
        issue_id,
        entry_id,
    }
}
