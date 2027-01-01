#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

#[tokio::test]
async fn debug_archive_trigger() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    // Check events columns
    let cols: Vec<String> = conn
        .query(
            "SELECT column_name FROM information_schema.columns WHERE table_name = 'events' ORDER BY ordinal_position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    println!("EVENTS COLUMNS: {:?}", cols);

    // Check archive table columns
    let cols2: Vec<String> = conn
        .query(
            "SELECT column_name FROM information_schema.columns WHERE table_name = 'reader_history_events_archive' ORDER BY ordinal_position",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    println!("ARCHIVE COLUMNS: {:?}", cols2);

    // Check triggers
    let triggers: Vec<String> = conn
        .query(
            "SELECT tgname FROM pg_trigger WHERE tgrelid = 'public.events'::regclass",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    println!("EVENTS TRIGGERS: {:?}", triggers);

    // Insert test data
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

    // Check row validity before delete
    let valid: bool = conn
        .query_one(
            "SELECT public.reader_history_row_valid('events', to_jsonb(ROW(1, 'roll', now(), NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, $1, $2, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL)))",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .get(0);
    println!("ROW VALID: {}", valid);

    // Delete and check archive
    let deleted: i32 = conn
        .execute("DELETE FROM events WHERE id = $1", &[&event_id])
        .await
        .unwrap();
    println!("Deleted rows: {}", deleted);

    let count: i64 = conn
        .query_one("SELECT count(*) FROM reader_history_events_archive WHERE id = $1", &[&event_id])
        .await
        .unwrap()
        .get(0);
    println!("Archive count: {}", count);
}
