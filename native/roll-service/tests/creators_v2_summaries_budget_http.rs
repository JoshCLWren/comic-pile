#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Addresses A8/A9 (#8356): a real authenticated HTTP request for creator
//! summaries on the shared 1,000-series fixture stays inside the 100,000-byte
//! per-action budget, and adding unrelated series, issues, identities,
//! ratings and manual credits does not grow the transferred rows.
//!
//! `measure_reader_bytes` counts the binary result payload of every row this
//! path charges (the deterministic lower bound, as `snapshot_cost` does for
//! the reading snapshot). The same request is also wrapped in
//! `db::transfer::measure`; on the plain disposable test database the
//! `start_counted()` pool's counting connector reports real wire bytes
//! instead of the TLS-only counter's zero, so a zero result is unmeasured
//! and fails the budget instead of passing silently. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::{body::to_bytes, http::StatusCode};
use comicpile_roll_service::{
    db::{snapshot_cost, transfer},
    router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::{Library, READ_ONCE_BYTE_BUDGET};

async fn measured_get(library: &Library, path: &str) -> (StatusCode, Value, u64, u64) {
    let request = library.request("GET", path, None);
    let ((response, result_bytes), wire_bytes) = transfer::measure(
        snapshot_cost::measure_reader_bytes(router(library.state().clone()).oneshot(request)),
    )
    .await;
    let response = response.expect("the application router is infallible");
    let status = response.status();
    let body = to_bytes(response.into_body(), 16 * 1024 * 1024)
        .await
        .expect("response body");
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value, result_bytes, wire_bytes)
}

async fn rate_fixture(conn: &deadpool_postgres::Object, user_id: i32, issue_id: i32, rating: f64) {
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         SELECT 'rate', TIMESTAMPTZ '2026-01-01 00:00:00+00', i.thread_id, i.id, $2, $1 \
         FROM issues i WHERE i.id = $3",
        &[&user_id, &rating, &issue_id],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn summaries_on_the_thousand_series_fixture_stay_bounded_and_do_not_grow() {
    let library = Library::start_counted().await;
    let user_id = library.user_id();
    let issue_ids: Vec<i32> = {
        let conn = library.state().pool.get().await.unwrap();
        let ids: Vec<i32> = conn
            .query(
                "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id \
                 WHERE t.user_id = $1 ORDER BY i.id LIMIT 5",
                &[&user_id],
            )
            .await
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect();
        let credits = json!([
            {"id": 55001, "name": "Budget Writer", "role": "writer"},
            {"id": 55002, "name": "Budget Penciler", "role": "penciler"}
        ]);
        for (index, issue_id) in ids.iter().enumerate() {
            let identity: i32 = conn
                .query_one(
                    "INSERT INTO external_identities (provider, entity_type, external_id, \
                     metadata_json, created_at, updated_at) \
                     VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
                    &[
                        &format!("4000-{}", 8_880_000 + index),
                        &json!({ "creator_credits": credits.clone() }),
                    ],
                )
                .await
                .unwrap()
                .get(0);
            conn.execute(
                "INSERT INTO issue_external_identity_mappings \
                 (issue_id, external_identity_id, status, created_at, updated_at) \
                 VALUES ($1, $2, 'confirmed', NOW(), NOW())",
                &[issue_id, &identity],
            )
            .await
            .unwrap();
        }
        let read_ids = ids[..3].to_vec();
        conn.execute(
            "UPDATE issues SET status = 'read' WHERE id = ANY($1::int[])",
            &[&read_ids],
        )
        .await
        .unwrap();
        rate_fixture(&conn, user_id, ids[0], 4.0).await;
        rate_fixture(&conn, user_id, ids[1], 3.0).await;
        ids
    };
    assert_eq!(issue_ids.len(), 5);

    let path = "/api/v2/creators/summaries?keys=creator:55001,creator:55002";
    let (status, _, _, _) = measured_get(&library, path).await;
    assert_eq!(status, StatusCode::OK);

    let (status, baseline, baseline_bytes, baseline_wire) = measured_get(&library, path).await;
    assert_eq!(status, StatusCode::OK, "{baseline:?}");
    assert!(baseline_bytes > 0, "the payload counter must observe rows");
    let writer = &baseline["summaries"]["creator:55001"];
    assert_eq!(writer["display_name"], "Budget Writer");
    assert_eq!(writer["normalized_roles"], json!(["writer"]));
    assert_eq!(writer["ratings_count"], 2);
    assert_eq!(writer["average_rating"], 3.5);
    assert_eq!(writer["read_unrated_count"], 1);
    assert_eq!(writer["upcoming_count"], 2);
    let penciler = &baseline["summaries"]["creator:55002"];
    assert_eq!(penciler["display_name"], "Budget Penciler");
    assert_eq!(penciler["normalized_roles"], json!(["penciler"]));
    assert_eq!(penciler["ratings_count"], 2);
    assert_eq!(penciler["average_rating"], 3.5);
    assert_eq!(penciler["read_unrated_count"], 1);
    assert_eq!(penciler["upcoming_count"], 2);
    assert!(
        baseline_bytes <= READ_ONCE_BYTE_BUDGET,
        "baseline payload {baseline_bytes} exceeds {READ_ONCE_BYTE_BUDGET}"
    );
    comicpile_roll_service::test_support::db_transfer::assert_wire_budget(
        "creator summaries baseline",
        baseline_wire,
    );

    // Grow the reader's unrelated library: 200 series x 5 issues, 100 credited
    // identities, ratings on every unrelated series, and 100 manual credits.
    let conn = library.state().pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO threads (user_id, title, format, issues_remaining, queue_position, \
         status, created_at, total_issues, reading_progress) \
         SELECT $1, 'Unrelated ' || n, 'Comic', 5, 1000 + n, 'active', \
                TIMESTAMPTZ '2026-01-01 00:00:00+00', 5, '0%' \
         FROM generate_series(1, 200) AS n",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
         SELECT t.id, p::text, CASE WHEN p = 1 THEN 'read' ELSE 'unread' END, \
                TIMESTAMPTZ '2026-01-01 00:00:00+00', p \
         FROM threads t CROSS JOIN generate_series(1, 5) AS p \
         WHERE t.user_id = $1 AND t.title LIKE 'Unrelated %'",
        &[&user_id],
    )
    .await
    .unwrap();
    let unrelated_issues: Vec<i32> = conn
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE t.user_id = $1 AND t.title LIKE 'Unrelated %' \
             ORDER BY i.id LIMIT 100",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    let count = unrelated_issues.len() as i32;
    let unrelated_identities: Vec<i32> = conn
        .query(
            "INSERT INTO external_identities (provider, entity_type, external_id, \
             metadata_json, created_at, updated_at) \
             SELECT 'comicvine', 'issue', '4000-' || (990000 + n)::text, \
                    json_build_object('creator_credits', json_build_array( \
                        json_build_object('id', 99999, 'name', 'Unrelated Creator', \
                                          'role', 'writer'))), \
                    TIMESTAMPTZ '2026-01-01 00:00:00+00', \
                    TIMESTAMPTZ '2026-01-01 00:00:00+00' \
             FROM generate_series(1, $1::integer) AS n RETURNING id",
            &[&count],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, created_at, updated_at) \
         SELECT mapping.issue_id, mapping.identity_id, 'confirmed', \
                TIMESTAMPTZ '2026-01-01 00:00:00+00', \
                TIMESTAMPTZ '2026-01-01 00:00:00+00' \
         FROM unnest($1::int[], $2::int[]) AS mapping(issue_id, identity_id)",
        &[&unrelated_issues, &unrelated_identities],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         SELECT 'rate', TIMESTAMPTZ '2026-01-01 00:00:00+00', i.thread_id, i.id, 4.0, $1 \
         FROM issues i JOIN threads t ON t.id = i.thread_id \
         WHERE t.user_id = $1 AND t.title LIKE 'Unrelated %' AND i.issue_number = '1'",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO thread_manual_credits (thread_id, name, role, \"position\") \
         SELECT t.id, 'Unrelated Manual ' || t.id, 'writer', 0 \
         FROM threads t WHERE t.user_id = $1 AND t.title LIKE 'Unrelated %' \
         ORDER BY t.id LIMIT 100",
        &[&user_id],
    )
    .await
    .unwrap();
    drop(conn);

    let (status, grown, grown_bytes, grown_wire) = measured_get(&library, path).await;
    assert_eq!(status, StatusCode::OK, "{grown:?}");
    assert_eq!(
        grown["summaries"], baseline["summaries"],
        "the requested creators must not change with unrelated growth"
    );
    assert_eq!(
        grown_bytes, baseline_bytes,
        "unchanged keys must not grow transferred rows"
    );
    assert!(grown_bytes <= READ_ONCE_BYTE_BUDGET);
    comicpile_roll_service::test_support::db_transfer::assert_wire_budget(
        "creator summaries after unrelated growth",
        grown_wire,
    );
    eprintln!(
        "#8356 1,000-series summaries: baseline_result_bytes={baseline_bytes} \
         warm_tls_db_bytes={baseline_wire} grown_result_bytes={grown_bytes} \
         grown_tls_db_bytes={grown_wire}"
    );
}
