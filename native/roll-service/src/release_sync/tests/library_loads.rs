//! The release check loads the library only when reading order or a series'
//! status changes (#7800).
use super::*;
use crate::db::snapshot_cost::{measure, SnapshotCost};

async fn run(state: &Arc<AppState>, rosters: Value) -> (SyncReport, SnapshotCost) {
    let sync = sync_released_issues_for_user_with_rosters(
        state,
        LIST_SYNC_USER_ID,
        list_sync_as_of(),
        Some(rosters),
    );
    let (report, cost) = measure(sync).await;
    let report = report.expect("release sync");
    assert_eq!(report.failed_sources, 0, "{:?}", report.failures);
    (report, cost)
}

async fn settled_state() -> Arc<AppState> {
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_list_sync_fixture(&connection, false).await;
    drop(connection);
    run(&state, list_sync_rosters()).await;
    state
}

async fn stored_flag(state: &Arc<AppState>) -> bool {
    let connection = crate::db::checkout(state).await.expect("flag connection");
    connection
        .query_one(
            "SELECT is_blocked FROM threads WHERE id = $1",
            &[&LIST_SYNC_THREAD_ID],
        )
        .await
        .expect("stored flag")
        .get(0)
}

#[tokio::test]
async fn an_unchanged_night_never_loads_the_library() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let connection = crate::db::checkout(&state).await.expect("connection");
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
             SELECT {LIST_SYNC_THREAD_ID} + n, {LIST_SYNC_USER_ID}, 'Series ' || n, 0, n + 1, 'completed', 1
             FROM generate_series(1, 5) n;
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             SELECT 387900 + n, {LIST_SYNC_THREAD_ID} + n, '1', 'read', NOW(), NOW(), 1
             FROM generate_series(1, 5) n;
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             SELECT 387900 + n, 'comicvine', 'series', '4050-' || (5000 + n), '{{}}'::json, NOW(), NOW()
             FROM generate_series(1, 5) n;
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             SELECT {LIST_SYNC_THREAD_ID} + n, 387900 + n, 'confirmed', NOW(), NOW()
             FROM generate_series(1, 5) n;
             INSERT INTO thread_release_follows
               (id, thread_id, external_identity_id, enabled, created_at, updated_at)
             SELECT 387900 + n, {LIST_SYNC_THREAD_ID} + n, 387900 + n, TRUE, NOW(), NOW()
             FROM generate_series(1, 5) n;"
        ))
        .await
        .expect("five more followed series");
    drop(connection);
    let mut rosters = list_sync_rosters();
    for n in 1..=5 {
        rosters[(5000 + n).to_string()] = serde_json::json!([
            {"id": (9100 + n).to_string(), "issue_number": "1", "store_date": "2024-01-01"}
        ]);
    }
    run(&state, rosters.clone()).await;

    let (report, cost) = run(&state, rosters).await;

    assert_eq!((report.created_issues, report.reused_issues), (0, 8));
    assert_eq!(cost.queries, 0, "six unchanged series");
}

#[tokio::test]
async fn new_titles_and_dates_are_saved_without_loading_the_library() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let mut rosters = list_sync_rosters();
    rosters["3874"][1]["name"] = "A better title".into();
    rosters["3874"][1]["store_date"] = "2999-01-01".into();
    let (_, cost) = run(&state, rosters).await;

    assert_eq!(cost.queries, 0);
    let connection = crate::db::checkout(&state).await.expect("connection");
    let stored = connection
        .query_one(
            "SELECT metadata_json::jsonb ->> 'name', metadata_json::jsonb ->> 'store_date' \
             FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '9002'",
            &[],
        )
        .await
        .expect("stored issue");
    let (name, date): (String, String) = (stored.get(0), stored.get(1));
    assert_eq!((name.as_str(), date.as_str()), ("A better title", "2999-01-01"));
}

#[tokio::test]
async fn a_changed_release_date_and_volume_reach_eligibility_without_a_library_load() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let blocked_before = stored_flag(&state).await;
    let mut rosters = list_sync_rosters();
    rosters["3874"][1]["store_date"] = "2999-01-01".into();
    rosters["3874"][1]["volume"] = serde_json::json!({"id": 3874, "name": "List Sync Revised"});
    let (_, cost) = run(&state, rosters).await;

    assert_eq!(cost.queries, 0, "a date or volume edit is not a reading-order change");
    let connection = crate::db::checkout(&state).await.expect("connection");
    let stored = connection
        .query_one(
            "SELECT metadata_json::jsonb ->> 'store_date', metadata_json::jsonb ->> 'volume_name' \
             FROM external_identities \
             WHERE provider = 'comicvine' AND entity_type = 'issue' AND external_id = '9002'",
            &[],
        )
        .await
        .expect("stored issue");
    let (date, volume): (String, String) = (stored.get(0), stored.get(1));
    assert_eq!((date.as_str(), volume.as_str()), ("2999-01-01", "List Sync Revised"));
    drop(connection);

    let user = crate::auth::AuthenticatedUser::from_id(LIST_SYNC_USER_ID);
    let validated = crate::option_inputs::load_option_inputs(&state, user)
        .await
        .expect("eligibility inputs");
    let frontier = validated
        .frontier_blockers()
        .expect("frontier blockers")
        .into_iter()
        .find(|frontier| frontier.thread_id == LIST_SYNC_THREAD_ID)
        .expect("list-sync frontier");
    assert_eq!(frontier.release_date.as_deref(), Some("2999-01-01"));
    assert_eq!(stored_flag(&state).await, blocked_before);
}

#[tokio::test]
async fn a_mapping_only_change_does_not_load_the_library() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let connection = crate::db::checkout(&state).await.expect("connection");
    // The issue exists by number but its external identity mapping is absent
    // and its roster metadata moved. That is mapping-only: no reading-order
    // change, so the before/after graph must not load the library (#7800).
    connection
        .batch_execute(&format!(
            "DELETE FROM issue_external_identity_mappings \
             WHERE issue_id = {LIST_SYNC_FIRST_ISSUE_ID}; \
             UPDATE external_identities SET metadata_json = '{{\"name\":\"Renamed\"}}'::jsonb \
             WHERE id = 387411;"
        ))
        .await
        .expect("detach issue mapping");
    drop(connection);

    let (_, cost) = run(&state, list_sync_rosters()).await;

    assert_eq!(cost.queries, 0, "mapping-only changes are not reading-order changes");
    let connection = crate::db::checkout(&state).await.expect("connection");
    let mapped: bool = connection
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM issue_external_identity_mappings \
             WHERE issue_id = $1)",
            &[&LIST_SYNC_FIRST_ISSUE_ID],
        )
        .await
        .expect("mapping")
        .get(0);
    assert!(mapped, "the roster still re-maps the existing issue");
}

#[tokio::test]
async fn a_new_issue_checks_reading_order() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let mut rosters = list_sync_rosters();
    rosters["3874"].as_array_mut().expect("roster").push(serde_json::json!(
        {"id": "9004", "issue_number": "4", "store_date": "2024-01-04"}
    ));
    let (report, cost) = run(&state, rosters).await;

    assert_eq!(report.created_issues, 1);
    assert_eq!(cost.queries, 2, "before and after");
}

#[tokio::test]
async fn a_series_that_becomes_active_again_gets_its_blocked_flag_refreshed() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    let expected = stored_flag(&state).await;
    let connection = crate::db::checkout(&state).await.expect("connection");
    connection
        .execute(
            "UPDATE threads SET status = 'completed', next_unread_issue_id = NULL, \
             is_blocked = NOT is_blocked WHERE id = $1",
            &[&LIST_SYNC_THREAD_ID],
        )
        .await
        .expect("finish the series with a stale flag");
    drop(connection);
    let (_, cost) = run(&state, list_sync_rosters()).await;

    assert_eq!(cost.queries, 1, "one flag refresh");
    assert_eq!(stored_flag(&state).await, expected);
}

/// Follow a second series (ComicVine volume 5001) whose issue #1 is read.
async fn follow_second_series(state: &Arc<AppState>, last_synced: &str) {
    let connection = crate::db::checkout(state).await.expect("connection");
    let thread = LIST_SYNC_THREAD_ID + 1;
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
             VALUES ({thread}, {LIST_SYNC_USER_ID}, 'Second series', 0, 2, 'completed', 1);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (387901, {thread}, '1', 'read', NOW(), NOW(), 1);
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (387901, 'comicvine', 'series', '4050-5001', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES ({thread}, 387901, 'confirmed', NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, thread_id, external_identity_id, enabled, created_at, updated_at, last_synced_at)
             VALUES (387901, {thread}, 387901, TRUE, NOW(), NOW(), {last_synced});"
        ))
        .await
        .expect("second followed series");
}

fn second_series_roster(issues: usize) -> Value {
    Value::Array(
        (1..=issues)
            .map(|n| {
                serde_json::json!({
                    "id": (9100 + n).to_string(),
                    "issue_number": n.to_string(),
                    "store_date": format!("2024-01-0{n}")
                })
            })
            .collect(),
    )
}

#[tokio::test]
async fn later_series_skip_the_before_load_while_reading_order_is_clean() {
    let _guard = DB_LOCK.lock().await;
    let state = settled_state().await;
    follow_second_series(&state, "NULL").await;
    let mut rosters = list_sync_rosters();
    rosters["5001"] = second_series_roster(1);
    run(&state, rosters.clone()).await;
    rosters["3874"].as_array_mut().expect("roster").push(serde_json::json!(
        {"id": "9004", "issue_number": "4", "store_date": "2024-01-04"}
    ));
    rosters["5001"] = second_series_roster(2);

    let (report, cost) = run(&state, rosters).await;

    assert_eq!(report.created_issues, 2);
    // First series: before and after. Second: after only, plus one flag
    // refresh because its finished series becomes active again. Was 5.
    assert_eq!(cost.queries, 4);
}

#[tokio::test]
async fn an_unrelated_historical_cycle_does_not_reject_a_clean_change() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    seed_list_sync_fixture(&connection, false).await;
    // The second followed series already contains a reader cycle between its
    // #1 and #2. The change below touches only the first series, so the
    // before/after comparison must see the same cycle edges and not reject.
    let second = LIST_SYNC_THREAD_ID + 1;
    connection
        .batch_execute(&format!(
            "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
             VALUES ({second}, {LIST_SYNC_USER_ID}, 'Second series', 0, 2, 'completed', 1);
             INSERT INTO issues (id, thread_id, issue_number, status, read_at, created_at, position)
             VALUES (387901, {second}, '1', 'read', NOW(), NOW(), 1),
                    (387902, {second}, '2', 'unread', NULL, NOW(), 2);
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (387901, 'comicvine', 'series', '4050-5001', '{{}}'::json, NOW(), NOW()),
                    (387903, 'comicvine', 'issue', '9101', '{{}}'::json, NOW(), NOW()),
                    (387904, 'comicvine', 'issue', '9102', '{{}}'::json, NOW(), NOW());
             INSERT INTO thread_external_series_mappings
               (thread_id, external_identity_id, status, created_at, updated_at)
             VALUES ({second}, 387901, 'confirmed', NOW(), NOW());
             INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES (387901, 387903, 'confirmed', NOW(), NOW()),
                    (387902, 387904, 'confirmed', NOW(), NOW());
             INSERT INTO thread_release_follows
               (id, thread_id, external_identity_id, enabled, created_at, updated_at, last_synced_at)
             VALUES (387901, {second}, 387901, TRUE, NOW(), NOW(), NULL);
             INSERT INTO dependencies (source_issue_id, target_issue_id, origin, created_at)
             VALUES (387902, 387901, 'reader', NOW()),
                    (387901, 387902, 'reader', NOW());"
        ))
        .await
        .expect("seed second-series cycle");
    drop(connection);

    let mut rosters = list_sync_rosters();
    rosters["3874"]
        .as_array_mut()
        .expect("roster")
        .push(serde_json::json!({"id": "9004", "issue_number": "4", "store_date": "2024-01-04"}));
    let (report, cost) = run(&state, rosters).await;

    assert_eq!(report.failed_sources, 0, "{:?}", report.failures);
    assert_eq!(report.created_issues, 3);
    // First series: before and around the new issues. Second series is
    // unchanged and, despite its historical cycle, loads nothing.
    assert_eq!(cost.queries, 2);
}

#[tokio::test]
async fn a_new_loop_in_a_series_that_skips_the_before_load_is_still_rejected() {
    let _guard = DB_LOCK.lock().await;
    let state = test_state().await;
    crate::test_support::reset(&state).await;
    let connection = crate::db::checkout(&state).await.expect("seed connection");
    // The list-sync series gets a reader prerequisite that its list append
    // turns into a loop. The second series runs first and adds a clean issue.
    seed_list_sync_fixture(&connection, true).await;
    connection
        .execute(
            "UPDATE thread_release_follows SET last_synced_at = '2000-01-01' WHERE id = $1",
            &[&LIST_SYNC_SOURCE_ID],
        )
        .await
        .expect("sync the list-sync series second");
    drop(connection);
    follow_second_series(&state, "NULL").await;
    let mut rosters = list_sync_rosters();
    rosters["5001"] = second_series_roster(2);

    let sync = sync_released_issues_for_user_with_rosters(
        &state,
        LIST_SYNC_USER_ID,
        list_sync_as_of(),
        Some(rosters),
    );
    let (report, cost) = measure(sync).await;
    let report = report.expect("release sync");

    // As above, the list-sync series skipped its before load. Was 5.
    assert_eq!(cost.queries, 4);
    assert_eq!((report.successful_sources, report.failed_sources), (1, 1));
    let failure = &report.failures[0];
    assert_eq!(failure.source_id, LIST_SYNC_SOURCE_ID);
    assert!(failure.error.contains("cycle validation failed"), "{}", failure.error);
}
