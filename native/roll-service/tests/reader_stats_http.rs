#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB-backed HTTP regressions for the reader-owned statistics resource (#5694).
//!
//! These hit the real mounted router against the disposable canonical schema:
//! reader isolation, completed-read semantics, undo, duplicate command keys,
//! reader-local day boundaries (including DST) and streak rules are all proven
//! on real PostgreSQL rows with deterministic timestamps.

#[allow(dead_code)]
mod reader_stats_support;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use comicpile_roll_service::{test_support, AppState};
use reader_stats_support::*;
use serde_json::{json, Value};
use std::sync::Arc;

/// Disposable canonical database, reset for this test.
async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn insert_thread(state: &Arc<AppState>, user_id: i32, title: &str) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO threads (user_id, title, issues_remaining, status,
                              queue_position, total_issues, reading_progress)
         VALUES ($1, $2, 3, 'active', 1, 10, '0%') RETURNING id",
        &[&user_id, &title],
    )
    .await
    .unwrap()
    .get::<_, i32>(0)
}

async fn insert_issue(state: &Arc<AppState>, thread_id: i32, issue_id: i32) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES ($1, $2, $3::text, 'unread', now(), $1) ON CONFLICT (id) DO NOTHING",
        &[&issue_id, &thread_id, &issue_id.to_string()],
    )
    .await
    .unwrap();
}

#[allow(clippy::too_many_arguments)]
async fn insert_event(
    state: &Arc<AppState>,
    user_id: i32,
    event_type: &str,
    at: &str,
    thread_id: i32,
    issue_id: i32,
    rating: Option<f64>,
    issues_read: Option<i32>,
    context: Option<Value>,
) {
    let timestamp: DateTime<Utc> = at.parse().unwrap();
    let conn = state.pool.get().await.unwrap();
    // Writers dual-write the queried context keys into the typed event columns;
    // test fixtures do the same so the column-based reads are fed.
    let dice_command_key = context
        .as_ref()
        .and_then(|c| c.get("dice_command_key").and_then(Value::as_str))
        .map(String::from);
    let issue_command_key = context
        .as_ref()
        .and_then(|c| c.get("issue_command_key").and_then(Value::as_str))
        .map(String::from);
    let undone_by_snapshot_id = context
        .as_ref()
        .and_then(|c| c.get("undone_by_snapshot_id").and_then(Value::as_i64))
        .and_then(|value| i32::try_from(value).ok());
    let undo_of_issue_read_operation = context.as_ref().and_then(|c| {
        c.get("undo_of_issue_read_operation")
            .and_then(Value::as_i64)
    });
    conn.execute(
        "INSERT INTO events (user_id, type, timestamp, thread_id, issue_id,
                             issue_number, rating, issues_read, context,
                             dice_command_key, issue_command_key,
                             undone_by_snapshot_id, undo_of_issue_read_operation)
         VALUES ($1, $2, $3, $4, $5, '1', $6, $7, $8::text::json, $9, $10, $11, $12)",
        &[
            &user_id,
            &event_type,
            &timestamp,
            &thread_id,
            &issue_id,
            &rating,
            &issues_read,
            &context.map(|value| value.to_string()),
            &dice_command_key,
            &issue_command_key,
            &undone_by_snapshot_id,
            &undo_of_issue_read_operation,
        ],
    )
    .await
    .unwrap();
}

fn reads_on(body: &Value, date: &str) -> i32 {
    body["calendar"]
        .as_array()
        .unwrap()
        .iter()
        .find(|day| day["date"] == date)
        .unwrap_or_else(|| panic!("no calendar day {date}"))["reads"]
        .as_i64()
        .unwrap() as i32
}

#[tokio::test]
async fn stats_are_owner_scoped_and_count_only_effective_completed_reads() {
    let (state, _guard) = database().await;
    let (owner_token, owner_csrf, owner_id) = register(&state, "stats_owner").await;
    let (other_token, other_csrf, other_id) = register(&state, "stats_other").await;
    let owner = (owner_token.as_str(), owner_csrf.as_str());
    let other = (other_token.as_str(), other_csrf.as_str());
    let owner_thread = insert_thread(&state, owner_id, "Owned Series").await;
    let other_thread = insert_thread(&state, other_id, "Someone Else").await;
    for issue_id in [101, 102, 103, 104] {
        insert_issue(&state, owner_thread, issue_id).await;
    }
    insert_issue(&state, other_thread, 901).await;

    // Manual Mark Read with a rating, plus an idempotent replay of the same
    // command key and a later rating-only correction.
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-03T10:00:00Z",
        owner_thread,
        101,
        Some(8.0),
        Some(1),
        Some(json!({"issue_command_key": "k1"})),
    )
    .await;
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-03T11:00:00Z",
        owner_thread,
        101,
        Some(9.0),
        Some(1),
        Some(json!({"issue_command_key": "k1"})),
    )
    .await;
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-03T12:00:00Z",
        owner_thread,
        101,
        Some(6.0),
        Some(0),
        Some(json!({"issue_command_key": "k1-correction"})),
    )
    .await;
    // Roll Mark Read and its dice companion are one logical action.
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-04T10:00:00Z",
        owner_thread,
        102,
        Some(4.0),
        Some(1),
        Some(json!({"issue_command_key": "k2", "source": "roll_offer"})),
    )
    .await;
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-04T10:00:01Z",
        owner_thread,
        102,
        Some(12.0),
        None,
        Some(json!({"dice_command_key": "roll-rating-1-k2"})),
    )
    .await;
    // A snapshot-undone read must not survive.
    insert_event(
        &state,
        owner_id,
        "rate",
        "2026-11-05T10:00:00Z",
        owner_thread,
        103,
        None,
        Some(1),
        Some(json!({"issue_command_key": "k3", "undone_by_snapshot_id": 7})),
    )
    .await;
    // Bulk Mark Read, later reversed by a compensating issue_unread.
    insert_event(
        &state,
        owner_id,
        "issue_read",
        "2026-11-05T12:00:00Z",
        owner_thread,
        104,
        None,
        None,
        None,
    )
    .await;
    insert_event(
        &state,
        owner_id,
        "issue_unread",
        "2026-11-06T12:00:00Z",
        owner_thread,
        104,
        None,
        None,
        None,
    )
    .await;
    // Events from another reader must never affect this reader's totals.
    insert_event(
        &state,
        other_id,
        "rate",
        "2026-11-03T09:00:00Z",
        other_thread,
        901,
        Some(2.0),
        Some(1),
        Some(json!({"issue_command_key": "foreign"})),
    )
    .await;

    let (status, body) = send(
        &state,
        owner,
        "/api/v2/readerStats?from=2026-11-03&to=2026-11-06&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["from"], "2026-11-03");
    assert_eq!(body["to"], "2026-11-06");
    assert_eq!(body["timezone"], "UTC");
    assert_eq!(body["has_any_history"], true, "{body}");
    assert_eq!(body["total_reads"], 2, "{body}");
    assert_eq!(body["distinct_issues"], 2, "{body}");
    assert_eq!(reads_on(&body, "2026-11-03"), 1);
    assert_eq!(reads_on(&body, "2026-11-04"), 1);
    assert_eq!(reads_on(&body, "2026-11-05"), 0);
    assert_eq!(reads_on(&body, "2026-11-06"), 0);
    assert_eq!(body["rated_issues"], 2, "{body}");
    assert_eq!(body["average_rating"], 5.0, "{body}");
    assert_eq!(body["longest_streak"], 2, "{body}");
    let series = body["top_series"].as_array().unwrap();
    assert_eq!(series.len(), 1, "{body}");
    assert_eq!(series[0]["thread_id"], owner_thread);
    assert_eq!(series[0]["read_count"], 2);
    assert_eq!(series[0]["distinct_issues"], 2);

    // A range with no completed reads is truthfully empty, not an error.
    let (status, empty) = send(
        &state,
        owner,
        "/api/v2/readerStats?from=2026-11-05&to=2026-11-06&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{empty}");
    assert_eq!(empty["has_any_history"], true, "{empty}");
    assert_eq!(empty["total_reads"], 0);
    assert_eq!(empty["distinct_issues"], 0);
    assert_eq!(empty["longest_streak"], 0);
    assert_eq!(empty["calendar"].as_array().unwrap().len(), 2);

    // The other reader only ever sees their own rows.
    let (status, foreign) = send(
        &state,
        other,
        "/api/v2/readerStats?from=2026-11-03&to=2026-11-06&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{foreign}");
    assert_eq!(foreign["total_reads"], 1);
    assert_eq!(foreign["distinct_issues"], 1);
    assert_eq!(foreign["has_any_history"], true, "{foreign}");
    assert_eq!(foreign["top_series"][0]["thread_id"], other_thread);

    // A reader with no History at all is distinct from a reader with an empty
    // selected period, so the UI can tell the two states apart (#5694).
    let (fresh_token, fresh_csrf, _) = register(&state, "stats_fresh").await;
    let (status, fresh) = send(
        &state,
        (fresh_token.as_str(), fresh_csrf.as_str()),
        "/api/v2/readerStats?from=2026-11-03&to=2026-11-06&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{fresh}");
    assert_eq!(fresh["total_reads"], 0, "{fresh}");
    assert_eq!(fresh["has_any_history"], false, "{fresh}");
}

#[tokio::test]
async fn calendar_days_follow_the_readers_iana_zone_across_dst() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_timezone").await;
    let thread = insert_thread(&state, user_id, "Timezone Series").await;
    for issue_id in 200..=205 {
        insert_issue(&state, thread, issue_id).await;
    }
    // 2026-11-01 08:00 UTC is the fall-back instant in America/Chicago.
    for (index, at) in [
        "2026-10-31T23:30:00Z", // 2026-10-31 18:30 CDT — outside the range
        "2026-11-01T05:30:00Z", // 2026-11-01 00:30 CDT
        "2026-11-01T06:30:00Z", // 2026-11-01 01:30 CDT
        "2026-11-01T14:00:00Z", // 2026-11-01 08:00 CST (after fall-back)
        "2026-11-02T05:30:00Z", // 2026-11-01 23:30 CST — still the first day
        "2026-11-02T06:30:00Z", // 2026-11-02 00:30 CST
    ]
    .into_iter()
    .enumerate()
    {
        insert_event(
            &state,
            user_id,
            "issue_read",
            at,
            thread,
            200 + index as i32,
            None,
            None,
            None,
        )
        .await;
    }

    let auth = (token.as_str(), csrf.as_str());
    let (status, chicago) = send(
        &state,
        auth,
        "/api/v2/readerStats?from=2026-11-01&to=2026-11-02&timezone=America%2FChicago",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{chicago}");
    assert_eq!(reads_on(&chicago, "2026-11-01"), 4, "{chicago}");
    assert_eq!(reads_on(&chicago, "2026-11-02"), 1, "{chicago}");
    assert_eq!(chicago["total_reads"], 5);
    assert_eq!(chicago["distinct_issues"], 5);
    assert_eq!(chicago["longest_streak"], 2);

    let (status, utc) = send(
        &state,
        auth,
        "/api/v2/readerStats?from=2026-11-01&to=2026-11-02&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{utc}");
    // A late-evening read moves to the next reader-local date in Chicago;
    // bucketing by raw UTC instants would give a different calendar.
    assert_eq!(reads_on(&utc, "2026-11-01"), 3);
    assert_eq!(reads_on(&utc, "2026-11-02"), 2);

    let (status, rejected) = send(
        &state,
        auth,
        "/api/v2/readerStats?days=7&timezone=Not%2FAZone",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
    assert!(rejected["detail"]
        .as_str()
        .is_some_and(|v| v.contains("timezone")));
}

#[tokio::test]
async fn current_streak_uses_today_and_yesterday_local_rule() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_streak").await;
    let thread = insert_thread(&state, user_id, "Streak Series").await;
    for issue_id in [301, 302, 303, 400] {
        insert_issue(&state, thread, issue_id).await;
    }
    let today = Utc::now().date_naive();
    for offset in [3_i64, 2, 1] {
        let date = today - chrono::Duration::days(offset);
        let at = format!("{date}T12:00:00Z");
        insert_event(
            &state,
            user_id,
            "issue_read",
            &at,
            thread,
            300 + offset as i32,
            None,
            None,
            None,
        )
        .await;
    }

    let auth = (token.as_str(), csrf.as_str());
    let (status, body) = send(&state, auth, "/api/v2/readerStats?days=7&timezone=UTC").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["current_streak"], 3, "{body}");
    assert_eq!(body["longest_streak"], 3, "{body}");
    assert_eq!(body["today_read"], false, "{body}");

    let today_at = format!("{today}T12:00:00Z");
    insert_event(
        &state,
        user_id,
        "issue_read",
        &today_at,
        thread,
        400,
        None,
        None,
        None,
    )
    .await;
    let (status, updated) = send(&state, auth, "/api/v2/readerStats?days=7&timezone=UTC").await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["current_streak"], 4, "{updated}");
    assert_eq!(updated["today_read"], true, "{updated}");
    assert_eq!(updated["total_reads"], 4, "{updated}");
}

#[tokio::test]
async fn legitimate_rereads_after_mark_unread_are_kept_but_duplicate_commands_are_not() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_reread").await;
    let thread = insert_thread(&state, user_id, "Re-read Series").await;
    for issue_id in [501, 502] {
        insert_issue(&state, thread, issue_id).await;
    }
    // One logical read with an idempotent replay.
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-10T10:00:00Z",
        thread,
        501,
        None,
        None,
        None,
    )
    .await;
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-10T10:00:00Z",
        thread,
        501,
        None,
        None,
        None,
    )
    .await;
    // An explicit unread followed by a genuine second read of the same issue.
    insert_event(
        &state,
        user_id,
        "issue_unread",
        "2026-11-11T10:00:00Z",
        thread,
        501,
        None,
        None,
        None,
    )
    .await;
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-12T10:00:00Z",
        thread,
        501,
        None,
        None,
        None,
    )
    .await;
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-12T11:00:00Z",
        thread,
        502,
        None,
        None,
        None,
    )
    .await;

    let auth = (token.as_str(), csrf.as_str());
    let (status, body) = send(
        &state,
        auth,
        "/api/v2/readerStats?from=2026-11-10&to=2026-11-12&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // 11-10 (one action despite the duplicate row), 11-12 (two issues).
    assert_eq!(body["total_reads"], 3, "{body}");
    assert_eq!(body["distinct_issues"], 2, "{body}");
    assert_eq!(body["longest_streak"], 1, "{body}");
    assert_eq!(body["top_series"][0]["read_count"], 3);
}

#[tokio::test]
async fn undoing_a_mark_unread_restores_state_without_fabricating_a_read() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_undo_unread").await;
    let thread = insert_thread(&state, user_id, "Undo Read Series").await;
    insert_issue(&state, thread, 601).await;

    // One genuine completed read, then an explicit mark-unread.
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-10T10:00:00Z",
        thread,
        601,
        None,
        None,
        None,
    )
    .await;
    insert_event(
        &state,
        user_id,
        "issue_unread",
        "2026-11-11T10:00:00Z",
        thread,
        601,
        None,
        None,
        None,
    )
    .await;
    // Undoing that unread writes a compensating issue_read at NOW() tagged by
    // issue_read_state. It restores the balance but is not a second read.
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-29T10:00:00Z",
        thread,
        601,
        None,
        None,
        Some(json!({"undo_of_issue_read_operation": 42})),
    )
    .await;

    let auth = (token.as_str(), csrf.as_str());
    let (status, body) = send(
        &state,
        auth,
        "/api/v2/readerStats?from=2026-11-10&to=2026-11-29&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_reads"], 1, "{body}");
    assert_eq!(body["distinct_issues"], 1, "{body}");
    assert_eq!(reads_on(&body, "2026-11-10"), 1, "{body}");
    assert_eq!(reads_on(&body, "2026-11-11"), 0, "{body}");
    assert_eq!(reads_on(&body, "2026-11-29"), 0, "{body}");
    assert_eq!(body["current_streak"], 0, "{body}");
}

#[tokio::test]
async fn current_streak_is_not_truncated_by_a_short_selected_range() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_short_range").await;
    let thread = insert_thread(&state, user_id, "Short Range Series").await;
    // Eight consecutive reading days ending yesterday. All are inside the
    // ten-year horizon but most fall outside a short selected range.
    let today = Utc::now().date_naive();
    for offset in [8_i64, 7, 6, 5, 4, 3, 2, 1] {
        let date = today - chrono::Duration::days(offset);
        let at = format!("{date}T12:00:00Z");
        let issue_id = 700 + offset as i32;
        insert_issue(&state, thread, issue_id).await;
        insert_event(
            &state,
            user_id,
            "issue_read",
            &at,
            thread,
            issue_id,
            None,
            None,
            None,
        )
        .await;
    }

    let auth = (token.as_str(), csrf.as_str());
    // A four-day selection covers only the last three of those reading days.
    let (status, body) = send(&state, auth, "/api/v2/readerStats?days=4&timezone=UTC").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total_reads"], 3, "{body}");
    assert_eq!(body["calendar"].as_array().unwrap().len(), 4, "{body}");
    // Totals and calendar honor the selection, but the current streak is the
    // full active run through yesterday, not a truncated range artifact.
    assert_eq!(body["current_streak"], 8, "{body}");
    assert_eq!(body["today_read"], false, "{body}");
    // Longest streak remains explicitly scoped to the selected history.
    assert_eq!(body["longest_streak"], 3, "{body}");
}

#[tokio::test]
async fn legacy_bulk_reads_are_counted_through_typed_columns() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) = register(&state, "stats_legacy").await;
    let thread = insert_thread(&state, user_id, "Legacy Series").await;
    insert_issue(&state, thread, 801).await;

    // One completed read of an owned issue counts normally.
    insert_event(
        &state,
        user_id,
        "issue_read",
        "2026-11-03T10:00:00Z",
        thread,
        801,
        None,
        None,
        None,
    )
    .await;

    // Legacy bulk reads carry no owned issue and no command key. The typed
    // columns are NULL for them, so they stay out of the per-issue totals but
    // are still reported as undated legacy reads (coverage note).
    let first: DateTime<Utc> = DateTime::parse_from_rfc3339("2026-11-03T11:00:00+00:00")
        .unwrap()
        .with_timezone(&Utc);
    let second: DateTime<Utc> = DateTime::parse_from_rfc3339("2026-11-03T12:00:00+00:00")
        .unwrap()
        .with_timezone(&Utc);
    let conn = state.pool.get().await.unwrap();
    for at in [first, second] {
        conn.execute(
            "INSERT INTO events (user_id, type, timestamp, thread_id, issue_id,
                                 issue_number, rating, issues_read, context,
                                 dice_command_key, issue_command_key,
                                 undone_by_snapshot_id, undo_of_issue_read_operation)
             VALUES ($1, 'issue_read', $2, $3, NULL, '1', NULL, 1, '{}'::json,
                     NULL, NULL, NULL, NULL)",
            &[&user_id, &at, &thread],
        )
        .await
        .unwrap();
    }

    let auth = (token.as_str(), csrf.as_str());
    let (status, body) = send(
        &state,
        auth,
        "/api/v2/readerStats?from=2026-11-03&to=2026-11-03&timezone=UTC",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Legacy bulk reads are excluded from completed-read totals; only the
    // owned issue read counts.
    assert_eq!(body["total_reads"], 1, "{body}");
    assert_eq!(body["distinct_issues"], 1, "{body}");
    assert_eq!(
        body["coverage_note"].as_str().unwrap(),
        "2 legacy read record(s) in this period have no owned issue and are excluded."
    );
}
