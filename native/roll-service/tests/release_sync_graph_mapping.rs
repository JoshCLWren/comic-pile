#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7230 mapping-only release sync blocked refresh regression test.

mod release_sync_graph_support;
use axum::http::StatusCode;
use release_sync_graph_support::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_mapping_only_change_refreshes_blocked() {
    let ctx = setup().await;
    seed_sync_fixture(&ctx.state, ctx.user_id, true).await;
    // Seed a confirmed-prerequisite blocker into SYNC_ISSUE_2 and a stale
    // blocked flag on its thread. The new ComicVine issue identity carries
    // volume_id metadata (bare digits, as the import writes it; not an issue
    // mapping yet) for the excluded volume, so the sync's mapping-only write
    // turns SYNC_ISSUE_2 into volume-excluded
    // evidence and the canonical refresh must clear the stale blocked flag.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO threads \
               (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress) \
              VALUES ({}, {}, 'Historical A', 1, 2, 'active', 1, 'not_started'); \
              INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) \
              VALUES ({}, {}, '1', 'unread', NOW(), 1); \
              INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
              VALUES ({}, {}, 'reader', NOW()); \
              INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
              VALUES ({}, 'comicvine', 'issue', '9103', '{{\"volume_id\": \"9999\"}}'::json, NOW(), NOW()); \
              INSERT INTO collection_exclusions (id, user_id, provider, external_volume_id, created_at) \
              VALUES ({}, {}, 'comicvine', '4050-9999', NOW()); \
              UPDATE threads SET is_blocked = TRUE WHERE id = {};",
            hist_a_thread(),
            ctx.user_id,
            hist_issue_a(),
            hist_a_thread(),
            hist_issue_a(),
            sync_issue_2(),
            excluded_volume_issue_identity(),
            exclusion_id(),
            ctx.user_id,
            sync_thread()
        ),
    )
    .await;
    // Future store_date keeps the existing SYNC_ISSUE_2 out of reuse/append;
    // the mapping and identity metadata are still written before the date gate.
    let previous = set_roster(json!({
        "3876": [
            {"id": "9103", "issue_number": "2", "store_date": "2025-01-01"}
        ]
    }));
    let (status, body) = sync_request(ctx.state.clone(), ctx.token.clone(), ctx.csrf.clone()).await;
    restore_roster(previous);
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    assert_eq!(body["result"]["reused_issues"], 0, "{body}");
    assert_eq!(
        body["result"]["future_skips"], 1,
        "the future-dated row must skip reuse/appending after the mapping write: {body}"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM dependencies \
                 WHERE source_issue_id = {} AND target_issue_id = {}",
                hist_issue_a(),
                sync_issue_2()
            )
        )
        .await,
        vec!["1".to_string()],
        "the seeded blocker edge must remain; the volume exclusion is what unblocks the thread"
    );
    let observed = texts(
        &ctx.state,
        &format!(
            "SELECT concat_ws('|', \
                 (SELECT is_blocked::text FROM threads WHERE id = {}), \
                 (SELECT count(*)::text FROM issues WHERE thread_id = {}), \
                 (SELECT count(*)::text FROM custom_cbl_entries WHERE list_id = {}), \
                 (SELECT count(*)::text FROM issue_external_identity_mappings m \
                  JOIN external_identities e ON e.id = m.external_identity_id \
                  WHERE m.issue_id = {} AND e.external_id = '9103' \
                  AND m.status = 'confirmed' AND e.metadata_json->>'volume_id' = '9999'))",
            sync_thread(),
            sync_thread(),
            sync_list(),
            sync_issue_2()
        ),
    )
    .await;
    assert_eq!(
        observed,
        vec!["false|2|1|1".to_string()],
        "mapping-only volume exclusion refreshes blocked without creating or appending: {body}"
    );
}
