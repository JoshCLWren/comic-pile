#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Addresses A7 (#8381): real authenticated HTTP requests for creator
//! discoveries on the shared 1,000-series fixture, measured with the #8358
//! counting pool. The warm request must be nonzero and stay inside the
//! 100,000-byte R8 wire budget; the cold first read is measured and reported
//! separately because cold connection/handshake bytes are credited at
//! checkout. Unrelated library growth (series and issues with no credits and
//! no ratings, which the discovery candidate set never sees) must not change
//! the response, the deterministic charged payload (ADR R9), or push the
//! same requested work past the budget. Requires
//! `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use axum::http::StatusCode;
use serde_json::{json, Value};

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::{Library, READ_ONCE_BYTE_BUDGET};

const PATH: &str = "/api/v2/creators/discoveries";

/// Seed one confirmed comicvine identity carrying one person credit, then map
/// it to `issue_id`. The normalize trigger fills the typed credit tables.
async fn credit_issue(
    conn: &deadpool_postgres::Object,
    issue_id: i32,
    external_id: &str,
    creator_id: i64,
    name: &str,
    role: &str,
) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) \
             RETURNING id",
            &[
                &external_id.to_string(),
                &json!({"creator_credits": [{"id": creator_id, "name": name, "role": role}]}),
            ],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

/// Refresh planner statistics after the fixture seeds and grows (#8368
/// pattern): the DML-only test role cannot ANALYZE tables it does not own, so
/// without this an unanalyzed fixture makes the planner estimate unknown
/// sizes and nested-loop the aggregate far past the request deadline.
async fn analyze_fixture() {
    let (admin, admin_connection) = tokio_postgres::connect(
        &comicpile_roll_service::test_support::process_admin_url(),
        tokio_postgres::NoTls,
    )
    .await
    .expect("admin analyze connection");
    tokio::spawn(async move {
        let _ = admin_connection.await;
    });
    admin.batch_execute("ANALYZE").await.expect("analyze fixture");
    drop(admin);
}

async fn rate(
    conn: &deadpool_postgres::Object,
    issue_id: i32,
    thread_id: i32,
    user_id: i32,
    rating: f64,
    timestamp: &str,
) {
    let timestamp: chrono::DateTime<chrono::Utc> =
        timestamp.parse().expect("valid seed timestamp");
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', $1, $2, $3, $4, $5)",
        &[&timestamp, &thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .unwrap();
}

/// Find one entry across all seven views by canonical creator key.
fn find_entry<'a>(body: &'a Value, key: &str) -> Option<&'a Value> {
    body["views"]
        .as_array()?
        .iter()
        .flat_map(|view| view["entries"].as_array().into_iter().flatten())
        .find(|entry| entry["canonical_creator_key"] == key)
}

fn view<'a>(body: &'a Value, mode: &str) -> &'a Value {
    body["views"]
        .as_array()
        .unwrap()
        .iter()
        .find(|view| view["mode"] == mode)
        .unwrap_or_else(|| panic!("view {mode} missing"))
}

/// One measured request: the counting-pool wire bytes (R8) plus the
/// deterministic charged result-payload bytes (the #8356 pattern). Socket
/// framing carries a small run-to-run variance, so exactness assertions use
/// the payload counter while the budget assertions use the wire counter.
struct Reading {
    wire_bytes: u64,
    payload_bytes: u64,
    status: StatusCode,
    body: Value,
}

async fn measured_discoveries(library: &Library) -> Reading {
    let request = library.request("GET", PATH, None);
    let (measured, payload_bytes) = comicpile_roll_service::db::snapshot_cost::measure_reader_bytes(
        library.send(request),
    )
    .await;
    Reading {
        wire_bytes: measured.wire_bytes,
        payload_bytes,
        status: measured.status,
        body: measured.body,
    }
}

#[tokio::test]
async fn discoveries_on_the_thousand_series_fixture_stay_bounded_and_do_not_grow() {
    let library = Library::start_counted().await;
    let user_id = library.user_id();
    let conn = library.state().pool.get().await.unwrap();

    // Sixteen fixture issues in id order: series one holds indices 0..10,
    // series two the rest. A bounded eligible population rides on them.
    let rows: Vec<(i32, i32)> = conn
        .query(
            "SELECT i.id, i.thread_id FROM issues i JOIN threads t ON t.id = i.thread_id \
             WHERE t.user_id = $1 ORDER BY i.id LIMIT 16",
            &[&user_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(rows.len(), 16, "the fixture supplies the seed issues");

    // Writer 838101: six dated ratings warming from 2.0 to 5.0 (trend plus
    // reliable sample). Artist 838102: four flat 4.0 ratings (below the
    // reliable minimum, unread eligible).
    let writer_ratings = [2.0, 2.5, 3.0, 4.0, 4.5, 5.0];
    for (offset, rating) in writer_ratings.iter().enumerate() {
        let (issue_id, thread_id) = rows[offset];
        credit_issue(
            &conn,
            issue_id,
            &format!("8381-{}", 100 + offset),
            838101,
            "Budget Discovery Writer",
            "writer",
        )
        .await;
        rate(
            &conn,
            issue_id,
            thread_id,
            user_id,
            *rating,
            &format!("2026-01-0{}T00:00:00Z", offset + 1),
        )
        .await;
    }
    for offset in 0..4i32 {
        let (issue_id, thread_id) = rows[10 + offset as usize];
        credit_issue(
            &conn,
            issue_id,
            &format!("8381-{}", 200 + offset),
            838102,
            "Budget Discovery Artist",
            "artist",
        )
        .await;
        rate(&conn, issue_id, thread_id, user_id, 4.0, "2026-02-01T00:00:00Z").await;
    }
    // One rated issue without any identity: honest incomplete coverage.
    let (bare_issue, bare_thread) = rows[15];
    rate(&conn, bare_issue, bare_thread, user_id, 3.0, "2026-02-02T00:00:00Z").await;
    // One manual-credit creator on series one's thread. It counts only on the
    // thread's rated issues that have no provider credit, so rate one of those.
    let (uncredited_issue, series_one_thread) = rows[6];
    assert_eq!(series_one_thread, rows[0].1, "the issue belongs to series one");
    rate(&conn, uncredited_issue, series_one_thread, user_id, 4.0, "2026-02-03T00:00:00Z").await;
    conn.execute(
        "INSERT INTO thread_manual_credits (thread_id, name, role, person_comicvine_id, \"position\") \
         VALUES ($1, 'Budget Discovery Manual', 'writer', NULL, 0)",
        &[&series_one_thread],
    )
    .await
    .unwrap();
    drop(conn);

    analyze_fixture().await;

    // Cold first read: measured and reported separately, never a silent zero.
    let cold = measured_discoveries(&library).await;
    assert_eq!(cold.status, StatusCode::OK, "{:?}", cold.body);
    assert!(
        cold.wire_bytes > 0,
        "cold: 0 database wire bytes measured; an unmeasured result cannot pass"
    );

    // Warm steady-state request: the R8 budget assertions.
    let warm = measured_discoveries(&library).await;
    assert_eq!(warm.status, StatusCode::OK, "{:?}", warm.body);
    assert!(
        warm.wire_bytes <= READ_ONCE_BYTE_BUDGET,
        "warm wire bytes {} exceed the {READ_ONCE_BYTE_BUDGET}-byte R8 budget",
        warm.wire_bytes
    );
    assert!(
        warm.payload_bytes > 0 && warm.payload_bytes <= READ_ONCE_BYTE_BUDGET,
        "warm payload bytes {} must be measured and inside the budget",
        warm.payload_bytes
    );

    // Response contract on the fixture: seven views, fixed sample constants,
    // honest coverage over exactly the twelve rated issues (eleven with
    // metadata), and the seeded eligible creators reach the views.
    let body = &warm.body;
    assert_eq!(body["views"].as_array().unwrap().len(), 7, "expected 7 views");
    assert_eq!(body["minimum_reliable_sample"], 5);
    assert_eq!(body["max_entries_per_view"], 10);
    assert_eq!(body["coverage"]["rated_issues_total"], 12);
    assert_eq!(body["coverage"]["rated_issues_with_creator_metadata"], 11);
    assert_eq!(body["coverage"]["ratings_complete"], false);
    let writer = find_entry(body, "creator:838101").expect("writer reaches a view");
    assert_eq!(writer["rated_issue_count"], 6);
    assert_eq!(writer["average_rating"], 3.5);
    let trend_entry = view(body, "moved_over_time")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["canonical_creator_key"] == "creator:838101")
        .expect("six warmed dated ratings reach moved_over_time");
    assert_eq!(trend_entry["trend_direction"], "warmed");
    assert_eq!(trend_entry["trend_sample_count"], 6);
    assert!(find_entry(body, "creator:838102").is_some(), "artist reaches a view");
    let manual = body["views"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|view| view["entries"].as_array().into_iter().flatten())
        .find(|entry| entry["display_name"] == "Budget Discovery Manual")
        .expect("manual-credit creator reaches a view");
    assert_eq!(
        manual["rated_issue_count"], 1,
        "manual credits must not add to issues that have provider credits"
    );

    // Grow the reader's unrelated library: 200 series with 2,000 unread
    // issues, no credits and no ratings. The same requested work must return
    // the identical response, the identical charged transfer (ADR R9) and
    // stay inside the same wire budget.
    library.grow_unrelated_series(1001, 200).await;
    analyze_fixture().await;
    let grown = measured_discoveries(&library).await;
    assert_eq!(grown.status, StatusCode::OK, "{:?}", grown.body);
    assert_eq!(grown.body, warm.body, "unrelated growth must not change the response");
    assert_eq!(
        grown.payload_bytes, warm.payload_bytes,
        "unrelated growth must not change the charged transfer (ADR R9)"
    );
    assert!(
        grown.wire_bytes <= READ_ONCE_BYTE_BUDGET,
        "grown wire bytes {} exceed the {READ_ONCE_BYTE_BUDGET}-byte R8 budget",
        grown.wire_bytes
    );

    // Many rated creators: 1,000 more, all credited on the one bare rated
    // issue. Only the creators a view shows cross the wire, so the read stays
    // inside the budget while the totals count everyone.
    let conn = library.state().pool.get().await.unwrap();
    let credits: Vec<Value> = (0..1000)
        .map(|n| json!({"id": 900_000 + n, "name": format!("Budget Crowd {n:04}"), "role": "writer"}))
        .collect();
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', '8381-999', $1, NOW(), NOW()) \
             RETURNING id",
            &[&json!({ "creator_credits": credits })],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
         (issue_id, external_identity_id, status, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW())",
        &[&bare_issue, &identity],
    )
    .await
    .unwrap();
    drop(conn);
    analyze_fixture().await;
    let crowded = measured_discoveries(&library).await;
    assert_eq!(crowded.status, StatusCode::OK, "{:?}", crowded.body);
    let most_read = view(&crowded.body, "most_read");
    assert_eq!(most_read["truncated"], true);
    assert_eq!(most_read["entries"].as_array().unwrap().len(), 10);
    assert!(
        most_read["total"].as_i64().unwrap() > 1000,
        "the total counts every rated creator: {}",
        most_read["total"]
    );
    assert!(
        crowded.wire_bytes <= READ_ONCE_BYTE_BUDGET,
        "wire bytes with 1,000 more rated creators {} exceed the \
         {READ_ONCE_BYTE_BUDGET}-byte R8 budget",
        crowded.wire_bytes
    );

    eprintln!(
        "#8381 1,000-series discoveries: cold_db_bytes={} warm_db_bytes={} \
         grown_db_bytes={} crowded_db_bytes={} warm_payload_bytes={} \
         grown_payload_bytes={} budget={}",
        cold.wire_bytes,
        warm.wire_bytes,
        grown.wire_bytes,
        crowded.wire_bytes,
        warm.payload_bytes,
        grown.payload_bytes,
        READ_ONCE_BYTE_BUDGET
    );
}