#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8385: a real authenticated `GET /api/v2/creators/{creator_key}` on the
//! shared 1,000-series fixture stays inside the 100,000-byte budget for a
//! creator credited across every series, and does not grow with library data
//! that does not credit them. Measured as database wire bytes (#8358).

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use serde_json::json;

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use snapshot_loads::{Library, Measured, SERIES};

const CREATOR: &str = "/api/v2/creators/creator:55001";

/// Credit `creator:55001` on the first three issues of every series, rate two of
/// them and mark all three read for every other series.
async fn seed_prolific_creator(library: &Library) {
    let conn = library.state().pool.get().await.unwrap();
    let user_id = library.user_id();
    conn.execute(
        "WITH credited AS (
             SELECT i.id AS issue_id, row_number() OVER (ORDER BY i.id) AS n
             FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE t.user_id = $1 AND i.position <= 3),
         identities AS (
             INSERT INTO external_identities (provider, entity_type, external_id,
                 metadata_json, created_at, updated_at)
             SELECT 'comicvine', 'issue', '4000-' || (700000 + n)::text,
                    json_build_object('creator_credits', json_build_array(
                        json_build_object('id', 55001, 'name', 'Prolific Writer',
                                          'role', 'writer'),
                        json_build_object('id', 55002, 'name', 'Other Artist',
                                          'role', 'penciler'))),
                    NOW(), NOW()
             FROM credited RETURNING id, external_id)
         INSERT INTO issue_external_identity_mappings
             (issue_id, external_identity_id, status, created_at, updated_at)
         SELECT c.issue_id, x.id, 'confirmed', NOW(), NOW()
         FROM credited c
         JOIN identities x ON x.external_id = '4000-' || (700000 + c.n)::text",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
         SELECT 'rate', TIMESTAMPTZ '2026-01-01 00:00:00+00', i.thread_id, i.id,
                0.5 * (1 + (i.thread_id + i.position) % 10), $1
         FROM issues i JOIN threads t ON t.id = i.thread_id
         WHERE t.user_id = $1 AND i.position <= 2",
        &[&user_id],
    )
    .await
    .unwrap();
    conn.execute(
        "UPDATE issues i SET status = 'read' FROM threads t
         WHERE t.id = i.thread_id AND t.user_id = $1
               AND i.position <= 3 AND t.queue_position % 2 = 0",
        &[&user_id],
    )
    .await
    .unwrap();
}

/// Data for the same reader that never credits `creator:55001`.
async fn grow_uncredited(library: &Library) {
    library.grow_unrelated_series(SERIES + 1, 4 * SERIES).await;
    let conn = library.state().pool.get().await.unwrap();
    let user_id = library.user_id();
    conn.execute(
        "INSERT INTO thread_manual_credits (thread_id, name, role, \"position\")
         SELECT t.id, 'Unrelated Manual ' || t.id, 'writer', 0
         FROM threads t WHERE t.user_id = $1 AND t.queue_position > $2",
        &[&user_id, &SERIES],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
         SELECT 'rate', TIMESTAMPTZ '2026-01-01 00:00:00+00', i.thread_id, i.id, 4.0, $1
         FROM issues i JOIN threads t ON t.id = i.thread_id
         WHERE t.user_id = $1 AND t.queue_position > $2 AND i.position = 1",
        &[&user_id, &SERIES],
    )
    .await
    .unwrap();
}

/// Refresh planner statistics after a bulk seed, as autovacuum does on a live
/// database. Without this the test raced autovacuum: with no statistics the
/// planner expects one row from each step and the detail read times out.
async fn refresh_statistics() {
    // The service role cannot analyze the tables, so use the owner connection.
    let (owner, connection) =
        tokio_postgres::connect(&test_support::process_admin_url(), tokio_postgres::NoTls)
            .await
            .unwrap();
    tokio::spawn(connection);
    owner.batch_execute("ANALYZE").await.unwrap();
}

async fn get_ok(library: &Library, path: &str) -> Measured {
    let measured = library.get(path).await;
    assert_eq!(measured.status, StatusCode::OK, "{path}: {}", measured.body);
    measured.assert_wire_budget(path);
    measured
}

#[tokio::test]
async fn detail_of_a_prolific_creator_stays_bounded_and_does_not_grow() {
    let library = Library::start_counted().await;
    seed_prolific_creator(&library).await;
    refresh_statistics().await;

    let cold = get_ok(&library, CREATOR).await;
    let warm = get_ok(&library, CREATOR).await;
    let body = &warm.body;
    assert_eq!(body["summary"]["display_name"], "Prolific Writer");
    assert_eq!(body["summary"]["normalized_roles"], json!(["writer"]));
    assert_eq!(body["summary"]["ratings_count"], 2 * SERIES);
    assert_eq!(body["summary"]["read_unrated_count"], SERIES / 2);
    assert_eq!(body["summary"]["upcoming_count"], SERIES / 2);
    assert_eq!(body["series_groups_total"], SERIES);
    assert_eq!(body["series_groups"].as_array().unwrap().len(), 50);
    assert_eq!(body["rated_issues"].as_array().unwrap().len(), 50);
    assert_eq!(body["read_unrated_issues"].as_array().unwrap().len(), 50);
    assert_eq!(body["upcoming_issues"].as_array().unwrap().len(), 50);

    let widest = format!("{CREATOR}?limit=100&cursor=");
    let first = get_ok(&library, &widest).await;
    let cursor = first.body["next_cursor"].as_str().expect("more pages");
    let next = get_ok(&library, &format!("{CREATOR}?limit=100&cursor={cursor}")).await;
    assert_ne!(next.body["rated_issues"], first.body["rated_issues"]);
    assert_eq!(next.body["summary"], first.body["summary"]);

    let missing = library.get("/api/v2/creators/creator:404404").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    missing.assert_wire_budget("missing creator");

    grow_uncredited(&library).await;
    refresh_statistics().await;
    get_ok(&library, CREATOR).await;
    let grown = get_ok(&library, CREATOR).await;
    assert_eq!(grown.body["summary"], warm.body["summary"]);
    assert_eq!(grown.body["series_groups"], warm.body["series_groups"]);
    assert_eq!(grown.body["rated_issues"], warm.body["rated_issues"]);
    assert!(
        grown.wire_bytes <= warm.wire_bytes + 512,
        "unrelated growth moved the read from {} to {} bytes",
        warm.wire_bytes,
        grown.wire_bytes
    );
    println!(
        "creator detail db bytes: cold {} warm {} widest {} grown {}",
        cold.wire_bytes, warm.wire_bytes, first.wire_bytes, grown.wire_bytes
    );
}
