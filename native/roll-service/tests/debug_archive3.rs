#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn debug_archive3() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let user_id: i32 = conn
        .query_one(
            "INSERT INTO users (username, email, password_hash) VALUES ('u1', 'u1@test.com', 'hash') RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, user_id, created_at, total_issues, reading_progress, is_blocked) VALUES ('t1', 'comic', 3, 1, 'active', $1, now(), 3, 'in_progress', false) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let event_id: i32 = conn
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, thread_id) VALUES ('roll', now(), $1, $2) RETURNING id",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    println!("Inserted event_id={}", event_id);

    // Check if row_valid returns true for the events row
    let row_json = serde_json::json!({
        "id": event_id,
        "type": "roll",
        "timestamp": "2027-01-01T00:00:00Z",
        "user_id": user_id,
        "thread_id": thread_id
    }).to_string();
    
    let valid: bool = conn
        .query_one(
            "SELECT public.reader_history_row_valid('events', $1::jsonb)",
            &[&row_json],
        )
        .await
        .unwrap()
        .get(0);
    println!("Row valid: {}", valid);

    // Check archive_reader_history function manually
    let _: () = conn
        .batch_execute("SELECT public.archive_reader_history()")
        .await
        .unwrap();
    
    let count_after: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_events_archive", &[])
        .await
        .unwrap()
        .get(0);
    println!("Archive count: {}", count_after);
    
    let history_id: Option<i64> = conn
        .query_opt("SELECT id FROM reader_history_records WHERE source_events_id = $1", &[&event_id])
        .await
        .unwrap()
        .map(|row| row.get(0));
    println!("History record id: {:?}", history_id);
}
