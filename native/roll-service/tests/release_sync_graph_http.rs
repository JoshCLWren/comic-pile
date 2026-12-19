#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7230 writer-matrix regressions for release-sync's exclusion and graph
//! guards. Every test mounts the real axum router against the canonical
//! PostgreSQL fixture and drives `POST /api/v2/releases/sync/runs`.

mod release_sync_graph_support;
use axum::http::StatusCode;
use release_sync_graph_support::*;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_reloads_exclusions_under_reader_lock() {
    let ctx = setup().await;
    seed_sync_fixture(&ctx.state, ctx.user_id, false).await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    // Hold the reader advisory lock, then start the sync. It must pass its
    // pre-lock exclusion fast check and block on the lock inside its source
    // transaction.
    let mut holder = ctx.state.pool.get().await.unwrap();
    let tx = holder.transaction().await.unwrap();
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&READER_LOCK, &ctx.user_id],
    )
    .await
    .unwrap();

    let sync_state = ctx.state.clone();
    let token = ctx.token.clone();
    let csrf = ctx.csrf.clone();
    let sync = tokio::spawn(async move { sync_request(sync_state, token, csrf).await });

    let observer = ctx.state.pool.get().await.unwrap();
    let mut waiting = false;
    for _ in 0..1_000_000 {
        let waiters: i64 = observer
            .query_one(
                "SELECT count(*) FROM pg_locks \
                 WHERE locktype = 'advisory' AND NOT granted \
                   AND classid::int = $1 AND objid::int = $2",
                &[&READER_LOCK, &ctx.user_id],
            )
            .await
            .unwrap()
            .get(0);
        if waiters >= 1 {
            waiting = true;
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        waiting,
        "release sync must wait for the per-reader advisory lock before its source writes"
    );

    // Commit a durable volume exclusion (`collection_exclusions`, as written by
    // stop-reading or an explicit collection exclusion; manual Queue shelving
    // writes no such row) while the sync is waiting. The sync's pre-lock
    // exclusion snapshot is now stale.
    let volume_external_id = format!("4050-{}", volume_id());
    tx.execute(
        "INSERT INTO collection_exclusions \
           (id, user_id, provider, external_volume_id, created_at) \
         VALUES ($1, $2, 'comicvine', $3, NOW())",
        &[&exclusion_id(), &ctx.user_id, &volume_external_id],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    drop(observer);
    drop(holder);

    let (status, body) = sync.await.unwrap();
    restore_roster(previous);
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["excluded_sources"], 1, "{body}");
    assert_eq!(body["result"]["skipped_sources"], 1, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM issues WHERE thread_id = {}",
                sync_thread()
            )
        )
        .await,
        vec!["1".to_string()],
        "the concurrently excluded volume must import no issue"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM custom_cbl_entries WHERE list_id = {}",
                sync_list()
            )
        )
        .await,
        vec!["1".to_string()],
        "the concurrently excluded volume must append no list entry"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT (last_synced_at IS NULL)::text FROM reading_plan_release_sources WHERE id = {}",
                sync_source()
            )
        )
        .await,
        vec!["true".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_allows_unrelated_historical_cycle_and_refreshes_canonical_blocked() {
    let ctx = setup().await;
    seed_sync_fixture(&ctx.state, ctx.user_id, false).await;
    seed_historical_cycle(&ctx.state, ctx.user_id).await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    let (status, body) = sync_request(ctx.state.clone(), ctx.token.clone(), ctx.csrf.clone()).await;
    restore_roster(previous);

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["failed_sources"], 0, "{body}");
    assert_eq!(body["result"]["successful_sources"], 1, "{body}");
    assert_eq!(body["result"]["created_issues"], 1, "{body}");
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT i.issue_number FROM custom_cbl_entries e \
                 JOIN issues i ON i.id = e.issue_id \
                 WHERE e.list_id = {} ORDER BY e.position, e.id",
                sync_list()
            )
        )
        .await,
        vec!["1".to_string(), "2".to_string()]
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT count(*)::text FROM dependencies \
                 WHERE source_issue_id = {} AND target_issue_id = {}",
                hist_issue_b(),
                hist_issue_a()
            )
        )
        .await,
        vec!["1".to_string()],
        "the unrelated historical cycle must remain untouched"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT id::text || ':' || is_blocked::text FROM threads \
                 WHERE id IN ({}, {}, {}) ORDER BY id",
                sync_thread(),
                hist_a_thread(),
                hist_b_thread()
            )
        )
        .await,
        vec![
            format!("{}:false", sync_thread()),
            format!("{}:true", hist_a_thread()),
            format!("{}:true", hist_b_thread()),
        ],
        "canonical containment blocks the historical cycle threads and leaves the healthy synced thread eligible"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT (last_synced_at IS NOT NULL)::text FROM reading_plan_release_sources WHERE id = {}",
                sync_source()
            )
        )
        .await,
        vec!["true".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn release_sync_rejects_new_cycle_and_rolls_back_source() {
    let ctx = setup().await;
    seed_sync_fixture(&ctx.state, ctx.user_id, true).await;
    // The append creates the strict authored edge #1 -> #2. Seed the explicit
    // reverse prerequisite #2 -> #1 so the projected graph has a hard cycle
    // that the strict authored edge cannot outrank.
    exec(
        &ctx.state,
        &format!(
            "INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at) \
             VALUES ({}, {}, 'reader', NOW());",
            sync_issue_2(),
            sync_issue_1()
        ),
    )
    .await;
    let previous = set_roster(json!({
        "3876": [
            {"id": "9101", "issue_number": "1", "store_date": "2024-01-01"},
            {"id": "9102", "issue_number": "2", "store_date": "2024-01-02"}
        ]
    }));

    let (status, body) = sync_request(ctx.state.clone(), ctx.token.clone(), ctx.csrf.clone()).await;
    restore_roster(previous);

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["result"]["failed_sources"], 1, "{body}");
    assert_eq!(body["result"]["successful_sources"], 0, "{body}");
    assert_eq!(body["result"]["created_issues"], 0, "{body}");
    let failure = body["result"]["failures"][0]["error"].as_str().unwrap();
    assert!(failure.contains("cycle validation failed"), "{body}");
    assert!(failure.contains("Release sync #1"), "{body}");
    assert!(failure.contains("Release sync #2"), "{body}");
    assert!(
        failure.contains("Release sync #2 --[Thread Release sync series order]--> Release sync #1"),
        "{body}"
    );
    assert!(failure.contains("Nothing was changed."), "{body}");

    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT issue_id::text FROM custom_cbl_entries \
                 WHERE list_id = {} ORDER BY position",
                sync_list()
            )
        )
        .await,
        vec![sync_issue_1().to_string()],
        "the cyclic append must roll back"
    );
    assert_eq!(
        texts(
            &ctx.state,
            &format!(
                "SELECT (last_synced_at IS NULL)::text FROM reading_plan_release_sources WHERE id = {}",
                sync_source()
            )
        )
        .await,
        vec!["true".to_string()],
        "a rejected source must not record a successful sync"
    );
}
