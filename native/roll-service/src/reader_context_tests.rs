//! Unit tests for `reader_context` (moved out to keep the module under its size cap).

use super::*;

#[test]
fn rounding_matches_python_round_half_even_on_exact_binary_value() {
    // Python: round(0.125, 2) == 0.12, round(0.375, 2) == 0.38,
    // round(2.675, 2) == 2.67 (binary value is below the tie).
    assert_eq!(py_round2(0.125), 0.12);
    assert_eq!(py_round2(0.375), 0.38);
    assert_eq!(py_round2(2.675), 2.67);
    assert_eq!(py_round2(3.5), 3.5);
}

#[test]
fn sum_is_compensated_like_cpython() {
    // CPython 3.12+: sum([0.1] * 10) == 1.0 (naive summation gives 0.9999999999999999).
    assert_eq!(py_sum(&[0.1; 10]), 1.0);
    assert_eq!(average(&[]), None);
    assert_eq!(average(&[4.0, 3.5]), Some(3.75));
}

#[test]
fn explanations_match_python_copy() {
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            10,
            10,
            20,
            Some("2"),
            None
        ),
        "A #1 can be read now. B #2 waits on it."
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            20,
            10,
            20,
            Some("2"),
            None
        ),
        "You must read A #1 first"
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "A #1",
            "B #2",
            Some("A"),
            99,
            10,
            20,
            Some("2"),
            None
        ),
        "A #1 can be read, but blocks B #2"
    );
    assert_eq!(
        edge_explanation(
            "dependency",
            "a missing issue",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            None
        ),
        "This issue can be read"
    );
    assert_eq!(
        edge_explanation(
            "continuity",
            "A #1",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            Some("item_read")
        ),
        "A #1 must be read before B #2"
    );
    assert_eq!(
        edge_explanation(
            "continuity",
            "A #1",
            "B #2",
            None,
            99,
            10,
            20,
            None,
            Some("checkpoint")
        ),
        "B #2 waits on a continuity checkpoint before it can be read"
    );
}

/// An undone rate event (marked via the typed column) is excluded from the
/// effective rating, the same rows the JSON filter once excluded.
#[tokio::test]
async fn undone_rate_event_is_excluded_from_effective_ratings() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("test database");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let conn = crate::db::checkout(&state).await.expect("connection");
    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (1, 'reader');
         INSERT INTO threads (id, title, issues_remaining, queue_position, status, user_id)
              VALUES (1, 'Series', 1, 1, 'active', 1);
         INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
              VALUES (10, 1, '1', 'unread', now(), 1);
         INSERT INTO events (user_id, type, timestamp, issue_id, rating)
              VALUES (1, 'rate', now(), 10, 4.0);",
    )
    .await
    .expect("seed");
    // A newer rating is undone via the typed column; the effective rating must
    // stay at 4.0, not 1.0.
    conn.execute(
        "INSERT INTO events (user_id, type, timestamp, issue_id, rating, undone_by_snapshot_id)
         VALUES (1, 'rate', now() + interval '1 second', 10, 1.0, 999)",
        &[],
    )
    .await
    .expect("insert undone rating");
    let ids = std::collections::BTreeSet::from([10]);
    let effective = effective_ratings(&conn, &ids).await.expect("ratings");
    let (rating, _) = effective.get(&10).expect("rating present");
    assert_eq!(*rating, 4.0);
}
