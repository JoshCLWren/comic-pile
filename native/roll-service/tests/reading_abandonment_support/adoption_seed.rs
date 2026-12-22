use super::{insert_entry, insert_issue, insert_list, insert_thread, Ctx};
use serde_json::json;

pub struct AdoptionSeed {
    pub list_id: i32,
    pub adoption_id: i32,
    pub source_list_id: i32,
    pub thread_id: i32,
    pub issue_id: i32,
    pub entry_id: i32,
}

/// Minimal ref for seeding another user's adoption with the same state pool.
pub struct CtxRef<'a> {
    pub state: &'a std::sync::Arc<comicpile_roll_service::AppState>,
    pub user_id: i32,
}

/// Seeds a personal shared-CBL adoption (list + entry + adoption + source link +
/// receipt) with created_artifacts pointing at the adoption-created issue/thread.
pub async fn seed_personal_adoption(ctx: &Ctx, prefix: &str, issue_status: &str) -> AdoptionSeed {
    let thread_id = insert_thread(ctx, ctx.user_id, &format!("{prefix}-thread"), "active", 1).await;
    let issue_id = insert_issue(ctx, thread_id, 1, issue_status).await;
    let list_id = insert_list(ctx, ctx.user_id, &format!("{prefix}-list"), "loose").await;
    let entry_id = insert_entry(ctx, list_id, issue_id, 1, false, "none").await;
    // A started adoption must have at least one read issue (so it is not
    // discard-eligible) AND at least one unread issue (so whole-list
    // reversible-stop has a non-empty scope). The unstarted case keeps a
    // single unread issue.
    if issue_status == "read" {
        let unread_issue_id = insert_issue(ctx, thread_id, 2, "unread").await;
        insert_entry(ctx, list_id, unread_issue_id, 2, false, "none").await;
    }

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
    // The live source link mirrors the committed selections: the JSON column
    // stays the dual-write rollback copy and the typed rows are the only read
    // path (#7650), so discard reads creation evidence from them.
    let link_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_source_links \
             (user_id, custom_cbl_list_id, cbl_source_list_id, source_revision_sha, source_content_hash, selections_json, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) RETURNING id",
            &[
                &ctx.user_id,
                &list_id,
                &source_list_id,
                &format!("{prefix}-rev"),
                &format!("{prefix}-hash"),
                &json!({"created_artifacts":{"issue_ids":[issue_id],"thread_ids":[thread_id]}}),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO cbl_source_link_decision_documents
           (link_id, has_selections, selections_entry_decisions,
            selections_series_decisions, selections_series_overrides,
            selections_adopted_issue_ids, selections_created_artifacts,
            created_artifacts_issue_ids, created_artifacts_thread_ids,
            has_overlap_decisions)
         VALUES ($1, TRUE, FALSE, FALSE, FALSE, FALSE, TRUE, TRUE, TRUE, FALSE)",
        &[&link_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO cbl_source_link_created_issues (link_id, issue_id) VALUES ($1, $2)",
        &[&link_id, &issue_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO cbl_source_link_created_threads (link_id, thread_id) VALUES ($1, $2)",
        &[&link_id, &thread_id],
    )
    .await
    .unwrap();
    // continuity_plans was retired (U1797683255 dropped table + plan_id column
    // from cbl_adoption_receipts). Receipt schema now uses custom_cbl_list_id.
    conn.execute(
        "INSERT INTO cbl_adoption_receipts \
             (user_id, cbl_source_list_id, custom_cbl_list_id, request_fingerprint, created_at, response_json) \
         VALUES ($1, $2, $3, $4, NOW(), $5::jsonb)",
        &[
            &ctx.user_id,
            &source_list_id,
            &list_id,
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
    // Production commit records previous_skipped=false for entries it flipped
    // from skipped=false (store/mod.rs: UPDATE ... WHERE skipped=false RETURNING
    // id; INSERT ... previous_skipped SELECT ..., false). This seed entry was
    // inserted as skipped=false above, matching that pre-abandonment state.
    conn.execute(
        "INSERT INTO reading_abandonment_entries (operation_id, entry_id, previous_skipped) \
         VALUES ($1, $2, false)",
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

pub async fn seed_personal_adoption_for(ctx: &CtxRef<'_>, prefix: &str) -> AdoptionSeed {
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
    // The live source link mirrors the committed selections: the JSON column
    // stays the dual-write rollback copy and the typed rows are the only read
    // path (#7650), so discard reads creation evidence from them.
    let link_id: i32 = conn
        .query_one(
            "INSERT INTO custom_cbl_source_links \
             (user_id, custom_cbl_list_id, cbl_source_list_id, source_revision_sha, source_content_hash, selections_json, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, NOW(), NOW()) RETURNING id",
            &[
                &ctx.user_id,
                &list_id,
                &source_list_id,
                &format!("{prefix}-rev"),
                &format!("{prefix}-hash"),
                &json!({"created_artifacts":{"issue_ids":[issue_id],"thread_ids":[thread_id]}}),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO cbl_source_link_decision_documents
           (link_id, has_selections, selections_entry_decisions,
            selections_series_decisions, selections_series_overrides,
            selections_adopted_issue_ids, selections_created_artifacts,
            created_artifacts_issue_ids, created_artifacts_thread_ids,
            has_overlap_decisions)
         VALUES ($1, TRUE, FALSE, FALSE, FALSE, FALSE, TRUE, TRUE, TRUE, FALSE)",
        &[&link_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO cbl_source_link_created_issues (link_id, issue_id) VALUES ($1, $2)",
        &[&link_id, &issue_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO cbl_source_link_created_threads (link_id, thread_id) VALUES ($1, $2)",
        &[&link_id, &thread_id],
    )
    .await
    .unwrap();
    // continuity_plans was retired (U1797683255 dropped table + plan_id column
    // from cbl_adoption_receipts). Receipt schema now uses custom_cbl_list_id.
    conn.execute(
        "INSERT INTO cbl_adoption_receipts \
             (user_id, cbl_source_list_id, custom_cbl_list_id, request_fingerprint, created_at, response_json) \
         VALUES ($1, $2, $3, $4, NOW(), $5::jsonb)",
        &[
            &ctx.user_id,
            &source_list_id,
            &list_id,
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
