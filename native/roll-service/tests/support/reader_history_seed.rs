//! Seeding fixture for the durable reader-history protection suite (#6743).
//!
//! Included only by `reader_history_protection.rs`; kept out of the shared
//! `reader_history` support module so the duplicate-reconciliation suite
//! does not compile unused helpers.

pub struct SeededSeries {
    pub thread_id: i32,
    pub read_issue_ids: Vec<i32>,
    pub rating_event_ids: Vec<i32>,
}

/// A Black Panther-style synthetic series: 24 issues, 12 read with ratings and
/// 12 unread, plus one read and one rating event for every read issue.
pub async fn seed_series(
    conn: &deadpool_postgres::Object,
    user_id: i32,
    title: &str,
) -> SeededSeries {
    let thread_id: i32 = conn
        .query_one(
            "INSERT INTO threads (title, format, issues_remaining, queue_position, status, \
                 user_id, created_at, total_issues, reading_progress, is_blocked) \
             VALUES ($1, 'comic', 12, 1, 'active', $2, NOW() - interval '60 days', 24, \
                 'in_progress', false) RETURNING id",
            &[&title, &user_id],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, read_at, created_at, position) \
         SELECT $1, n::text, \
                CASE WHEN n <= 12 THEN 'read' ELSE 'unread' END, \
                CASE WHEN n <= 12 THEN NOW() - interval '30 days' + n * interval '1 day' END, \
                NOW() - interval '60 days' + n * interval '1 day', n \
         FROM generate_series(1, 24) n",
        &[&thread_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, issues_read) \
         SELECT 'read', i.read_at, $2, i.thread_id, i.id, i.issue_number, 1 \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, user_id, thread_id, issue_id, issue_number, rating) \
         SELECT 'rate', i.read_at + interval '1 minute', $2, i.thread_id, i.id, \
                i.issue_number, 4.0 + (i.position % 5) \
         FROM issues i WHERE i.thread_id = $1 AND i.status = 'read'",
        &[&thread_id, &user_id],
    )
    .await
    .unwrap();
    let read_issue_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM issues WHERE thread_id = $1 AND status = 'read' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    let rating_event_ids: Vec<i32> = conn
        .query(
            "SELECT id FROM events WHERE thread_id = $1 AND type = 'rate' ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    SeededSeries {
        thread_id,
        read_issue_ids,
        rating_event_ids,
    }
}
