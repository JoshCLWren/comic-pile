//! Upstream-bound proof for the snapshot aggregation itself.

use super::*;

#[test]
fn frontier_diagnostics_statement_reports_both_columns() {
    let sql = frontier_diagnostics_statement();
    assert!(sql.contains("legacy_dependency_rows"));
    // #5993: unknown-historical prerequisites are enforced, so frontier
    // diagnostics report only converted rows as inert evidence.
    assert!(sql.contains("d.origin = 'converted'"));
    assert!(sql.contains("jsonb_agg"));
    // Literal SQL cap (40 findings x 40 evidence) plus the bounded
    // cap + 1 probe the count reports from.
    assert!(sql.contains("LIMIT 1600"), "statement cap changed: {sql}");
    assert!(sql.contains("LIMIT 1601"), "bounded probe missing: {sql}");
    assert!(sql.contains("count(*) FROM legacy_dependency_rows"));
}

/// Snapshot aggregation is bounded at its source: with more owned issues
/// than the cap, the JSON holds exactly the cap and the carried count is
/// the cap + 1 probe, not the true total. Removing either the CTE `LIMIT`
/// or the bounded count makes the count the full seeded total.
#[tokio::test]
async fn snapshot_aggregation_stops_at_the_issue_cap_probe() {
    let cap = crate::reading_constraints::MAX_SNAPSHOT_ISSUES;
    let seeded = cap + 50;
    let state = crate::test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("cap fixture connection");
    conn.batch_execute(&format!(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9901, 'cap-reader', NOW());
        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (9901, 9901, 'Cap thread', {seeded}, 1, 'active', NOW());
        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position)
        SELECT 200000 + g, 9901, g::text, 'unread', NOW(), g
        FROM generate_series(1, {seeded}) AS g;
        "#
    ))
    .await
    .expect("seed over-cap library");
    drop(conn);

    let snapshot = snapshot_for(&state, 9901).await;
    assert_eq!(snapshot.issues.len(), cap);
    let counts = snapshot.snapshot_counts.as_ref().expect("counts carried");
    assert_eq!(counts.issues, cap as i64 + 1);
    assert_eq!(counts.threads, 1);
    let error = assemble_snapshot(snapshot).expect_err("over budget");
    assert!(
        matches!(&error, ApiError::Unprocessable(message)
            if message == crate::reading_constraints::GRAPH_BUDGET_EXCEEDED_MESSAGE),
        "{error:?}"
    );
}
