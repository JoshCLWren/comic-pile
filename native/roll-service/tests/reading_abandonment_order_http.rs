#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Branch-mode abandonment order regression (#6745).
//!
//! The source list is seeded so that saved position order differs from entry
//! insertion order, issue id order and series title order. A branch commit
//! anchored in the middle abandons the tail; the survivors on both sides of
//! the abandoned run must keep their exact recorded sequence across commit and
//! restore. History and ratings are asserted row by row, never by count.

mod reading_abandonment_support;

use axum::http::StatusCode;
use reading_abandonment_support::*;
use serde_json::json;
use std::collections::BTreeMap;

struct OrderFixture {
    list_id: i32,
    anchor_issue: i32,
    anchor_position: i32,
    /// Position order of the six survivors' issues.
    survivor_issues: Vec<i32>,
    /// Position order of the three abandoned entries' issues and entry ids.
    abandoned: Vec<(i32, i32)>,
    history_issues: Vec<i32>,
    read_issue_by_series: BTreeMap<&'static str, i32>,
    thread_by_series: BTreeMap<&'static str, i32>,
}

/// Nine one-issue series on a strict list. Threads/issues are created in
/// alphabetical order, entries in a shuffled order with shuffled positions:
/// position order (Zulu, Alpha, Mike, Bravo, Yankee, Kilo, Delta, Charlie,
/// Echo) matches neither id order nor title order.
async fn seed_order_fixture(ctx: &Ctx) -> OrderFixture {
    let titles = [
        "Alpha", "Bravo", "Charlie", "Delta", "Echo", "Kilo", "Mike", "Yankee", "Zulu",
    ];
    let mut thread_by_series = BTreeMap::new();
    for (index, title) in titles.iter().enumerate() {
        thread_by_series.insert(
            *title,
            insert_thread(ctx, ctx.user_id, title, "active", index as i32 + 1).await,
        );
    }
    let list_id = insert_list(ctx, ctx.user_id, "Shuffled order list", "strict").await;

    // Insertion order is intentionally unrelated to the saved positions.
    let placement = [
        ("Mike", 30),
        ("Zulu", 10),
        ("Bravo", 40),
        ("Alpha", 20),
        ("Yankee", 50),
        ("Kilo", 60),
        ("Delta", 70),
        ("Echo", 90),
        ("Charlie", 80),
    ];
    let mut issue_by_series = BTreeMap::new();
    let mut entry_by_series = BTreeMap::new();
    for (title, position) in placement {
        let issue = insert_issue(ctx, thread_by_series[title], 1, "unread").await;
        let entry = insert_entry(ctx, list_id, issue, position, false, "none").await;
        issue_by_series.insert(title, issue);
        entry_by_series.insert(title, entry);
    }

    // Read history in a surviving series, the anchor series and a series
    // abandoned only by the branch tail.
    let mut read_issue_by_series = BTreeMap::new();
    for title in ["Zulu", "Delta", "Charlie"] {
        read_issue_by_series.insert(
            title,
            insert_issue(ctx, thread_by_series[title], 2, "read").await,
        );
    }

    OrderFixture {
        list_id,
        anchor_issue: issue_by_series["Delta"],
        anchor_position: 70,
        survivor_issues: ["Zulu", "Alpha", "Mike", "Bravo", "Yankee", "Kilo"]
            .iter()
            .map(|title| issue_by_series[*title])
            .collect(),
        abandoned: ["Delta", "Charlie", "Echo"]
            .iter()
            .map(|title| (issue_by_series[*title], entry_by_series[*title]))
            .collect(),
        history_issues: read_issue_by_series.values().copied().collect(),
        read_issue_by_series,
        thread_by_series,
    }
}

fn survivor_entry_ids(rows: &[(i32, i32, i32, String, bool)]) -> Vec<i32> {
    rows.iter().filter(|row| !row.4).map(|row| row.0).collect()
}

fn survivor_issue_ids(rows: &[(i32, i32, i32, String, bool)]) -> Vec<i32> {
    rows.iter().filter(|row| !row.4).map(|row| row.1).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn branch_commit_and_restore_preserve_exact_survivor_order_and_history() {
    let url = comicpile_roll_service::test_support::database_url().await;
    let ctx = setup_with_url("raborder", url).await;
    let fx = seed_order_fixture(&ctx).await;

    // One genuine reader event per side of the branch, with distinct ratings.
    for (title, rating) in [("Zulu", 8.5), ("Charlie", 6.5)] {
        ctx.state
            .pool
            .get()
            .await
            .unwrap()
            .execute(
                "INSERT INTO events (type, rating, thread_id, issue_id, user_id, timestamp) \
                 VALUES ('rate', $1, $2, $3, $4, NOW())",
                &[
                    &rating,
                    &fx.thread_by_series[title],
                    &fx.read_issue_by_series[title],
                    &ctx.user_id,
                ],
            )
            .await
            .unwrap();
    }

    let rows_before = source_entry_rows(&ctx, fx.list_id).await;
    // The branch anchor sits at position 70, so every earlier entry survives.
    let survivors_before = rows_before
        .iter()
        .filter(|row| row.2 < fx.anchor_position)
        .cloned()
        .collect::<Vec<_>>();
    let survivor_entry_ids_before = survivors_before.iter().map(|row| row.0).collect::<Vec<_>>();
    let survivor_issue_ids_before = survivors_before.iter().map(|row| row.1).collect::<Vec<_>>();
    // Positive proof the fixture is non-degenerate: at least five survivors,
    // in an order that matches neither ascending id nor title order.
    assert!(survivor_entry_ids_before.len() >= 5, "{rows_before:?}");
    assert_eq!(survivor_issue_ids_before, fx.survivor_issues);
    let mut sorted_survivor_ids = survivor_entry_ids_before.clone();
    sorted_survivor_ids.sort_unstable();
    assert_ne!(survivor_entry_ids_before, sorted_survivor_ids);
    let mut sorted_survivor_issues = survivor_issue_ids_before.clone();
    sorted_survivor_issues.sort_unstable();
    assert_ne!(survivor_issue_ids_before, sorted_survivor_issues);

    let history_before = issue_history_rows(&ctx, &fx.history_issues).await;
    let events_before = event_rows(&ctx).await;
    let expected_events = vec![
        (
            "rate".to_string(),
            Some(8.5),
            Some(fx.thread_by_series["Zulu"]),
            Some(fx.read_issue_by_series["Zulu"]),
            ctx.user_id,
        ),
        (
            "rate".to_string(),
            Some(6.5),
            Some(fx.thread_by_series["Charlie"]),
            Some(fx.read_issue_by_series["Charlie"]),
            ctx.user_id,
        ),
    ];
    assert_eq!(events_before, expected_events);

    let preview_path = format!("/api/v2/reading-lists/{}/abandonment-previews", fx.list_id);
    let commit_path = format!("/api/v2/reading-lists/{}/abandonments", fx.list_id);
    let request = json!({"mode": "branch", "anchor_issue_id": fx.anchor_issue});
    let (status, preview) = send(
        &ctx.state,
        authed(
            "POST",
            &preview_path,
            &ctx.token,
            &ctx.csrf,
            Some(request.clone()),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview:?}");
    let affected_threads: Vec<i64> = preview["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|series| series["thread_id"].as_i64().unwrap())
        .collect();
    let mut expected_threads = vec![
        fx.thread_by_series["Delta"],
        fx.thread_by_series["Charlie"],
        fx.thread_by_series["Echo"],
    ];
    expected_threads.sort_unstable();
    assert_eq!(
        affected_threads,
        expected_threads
            .iter()
            .map(|id| *id as i64)
            .collect::<Vec<_>>(),
        "{preview:?}"
    );
    let scope_hash = preview["scope_hash"].as_str().unwrap().to_owned();

    let (status, operation) = send(
        &ctx.state,
        authed(
            "POST",
            &commit_path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({
                "mode": "branch",
                "anchor_issue_id": fx.anchor_issue,
                "expected_scope_hash": scope_hash,
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{operation:?}");
    let operation_id = operation["id"].as_i64().unwrap();

    // Exact survivor sequence after commit: element by element, in order,
    // including entry id, issue id, saved position, gate and skip state.
    let rows_after = source_entry_rows(&ctx, fx.list_id).await;
    assert_eq!(rows_after.len(), rows_before.len());
    assert_eq!(survivor_entry_ids(&rows_after), survivor_entry_ids_before);
    assert_eq!(survivor_issue_ids(&rows_after), survivor_issue_ids_before);
    let survivors_after = rows_after
        .iter()
        .filter(|row| !row.4)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(survivors_after, survivors_before);
    let abandoned_after = rows_after
        .iter()
        .filter(|row| row.4)
        .map(|row| (row.1, row.0, row.2))
        .collect::<Vec<_>>();
    let expected_abandoned: Vec<(i32, i32, i32)> = fx
        .abandoned
        .iter()
        .copied()
        .zip([70, 80, 90])
        .map(|((issue, entry), position)| (issue, entry, position))
        .collect();
    assert_eq!(abandoned_after, expected_abandoned);

    // History is asserted row by row: every read issue keeps its exact
    // (id, status, read_at) row, on both the surviving and abandoned sides.
    assert_eq!(
        issue_history_rows(&ctx, &fx.history_issues).await,
        history_before
    );
    for (title, issue) in &fx.read_issue_by_series {
        let row = issue_history_rows(&ctx, &[*issue]).await;
        assert_eq!(row.len(), 1, "{title}");
        assert_eq!(row[0].0, *issue, "{title}");
        assert_eq!(row[0].1, "read", "{title}");
        assert!(row[0].2.is_some(), "{title}");
    }
    // The abandoned unread issue is not marked read and gains no history.
    let abandoned_unread = fx.abandoned[2].0;
    assert_eq!(issue_status(&ctx, abandoned_unread).await, "unread");
    let unread_history = issue_history_rows(&ctx, &[abandoned_unread]).await;
    assert_eq!(
        unread_history,
        vec![(abandoned_unread, "unread".to_string(), None)]
    );
    assert_eq!(event_rows(&ctx).await, expected_events);

    let restore_path = format!(
        "/api/v2/reading-lists/{}/abandonments/{operation_id}",
        fx.list_id
    );
    let (status, restored) = send(
        &ctx.state,
        authed("DELETE", &restore_path, &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored:?}");
    assert_eq!(restored["status"], "restored");

    // Restore returns the exact same ordered participation, not a repack.
    let rows_restored = source_entry_rows(&ctx, fx.list_id).await;
    assert_eq!(rows_restored, rows_before);
    let survivors_restored = rows_restored
        .iter()
        .filter(|row| row.2 < fx.anchor_position)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(survivors_restored, survivors_before);
    assert_eq!(
        issue_history_rows(&ctx, &fx.history_issues).await,
        history_before
    );
    assert_eq!(event_rows(&ctx).await, expected_events);
}
