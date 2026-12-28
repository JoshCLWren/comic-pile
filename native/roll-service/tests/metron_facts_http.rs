#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7808: Metron publishing facts are served on one owner-scoped comic
//! details read, bounded and inside the 100 KB per-action budget (#7616).
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use comicpile_roll_service::test_support;
use snapshot_loads::{Library, READ_ONCE_BYTE_BUDGET};

const IDENTITY_ID: i32 = 9_100_001;
const OTHER_IDENTITY_ID: i32 = 9_100_002;

async fn seed_identity(
    library: &Library,
    issue_id: i32,
    identity_id: i32,
    external_id: &str,
) {
    let connection = library.state().pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO external_identities \
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ($1, 'comicvine', 'issue', $2, '{}'::json, NOW(), NOW())",
            &[&identity_id, &external_id],
        )
        .await
        .unwrap();
    connection
        .execute(
            "INSERT INTO issue_external_identity_mappings \
               (issue_id, external_identity_id, status, created_at, updated_at) \
             VALUES ($1, $2, 'confirmed', NOW(), NOW())",
            &[&issue_id, &identity_id],
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn metron_facts_are_owner_scoped_bounded_and_within_the_comic_details_budget() {
    let library = Library::start().await;
    let connection = library.state().pool.get().await.unwrap();
    let issue_ids: Vec<i32> = connection
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id \
             WHERE t.user_id=$1 ORDER BY i.id LIMIT 3",
            &[&library.user_id()],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(issue_ids.len(), 3);
    drop(connection);

    // The first issue has no Metron facts at all.
    let missing = library
        .get(&format!("/api/v2/issues/{}/metron", issue_ids[0]))
        .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.body);
    assert!(missing.body.is_null());

    // The second issue has a full Metron fact set, including a leading-zero
    // barcode and more variant/reprint ids than a single response may ship.
    seed_identity(&library, issue_ids[1], IDENTITY_ID, "4000-7808001").await;
    {
        let connection = library.state().pool.get().await.unwrap();
        connection
            .execute(
                "INSERT INTO metron_issue_facts \
                   (external_identity_id, metron_issue_key, price, page_count, upc, sku) \
                 VALUES ($1, 7808001, 3.99, 32, '001234567890', 'SKU-1')",
                &[&IDENTITY_ID],
            )
            .await
            .unwrap();
        for n in 1..=150_i64 {
            connection
                .execute(
                    "INSERT INTO metron_issue_variants (external_identity_id, variant_metron_issue_id) \
                     VALUES ($1, $2)",
                    &[&IDENTITY_ID, &(9000 + n)],
                )
                .await
                .unwrap();
            connection
                .execute(
                    "INSERT INTO metron_issue_reprints (external_identity_id, reprint_metron_issue_id) \
                     VALUES ($1, $2)",
                    &[&IDENTITY_ID, &(9100 + n)],
                )
                .await
                .unwrap();
        }
    }

    let facts = library
        .get(&format!("/api/v2/issues/{}/metron", issue_ids[1]))
        .await;
    assert_eq!(facts.status, StatusCode::OK, "{}", facts.body);
    assert_eq!(facts.body["metron_issue_id"], 7_808_001);
    assert_eq!(facts.body["price"], "3.99");
    assert_eq!(facts.body["page_count"], 32);
    assert_eq!(facts.body["barcode"], "001234567890");
    let variants = facts.body["variants"].as_array().unwrap();
    let reprints = facts.body["reprints"].as_array().unwrap();
    assert_eq!(variants.len(), 100);
    assert_eq!(variants[0], 9001);
    assert_eq!(variants[99], 9100);
    assert_eq!(reprints.len(), 100);
    assert_eq!(reprints[0], 9101);
    assert_eq!(reprints[99], 9200);

    // A different reader's Metron facts are never visible: ownership fails 404.
    let (_, _, other_user_id) =
        test_support::seeded_user::seed_user(library.state(), "metron-other-reader").await;
    let connection = library.state().pool.get().await.unwrap();
    let other_thread: i32 = connection
        .query_one(
            "INSERT INTO threads (title, issues_remaining, queue_position, status, user_id) \
             VALUES ('Other reader', 1, 1, 'active', $1) RETURNING id",
            &[&other_user_id],
        )
        .await
        .unwrap()
        .get(0);
    let other_issue: i32 = connection
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, status, created_at, position) \
             VALUES ($1, '1', 'unread', NOW(), 1) RETURNING id",
            &[&other_thread],
        )
        .await
        .unwrap()
        .get(0);
    drop(connection);
    seed_identity(&library, other_issue, OTHER_IDENTITY_ID, "4000-7808002").await;
    {
        let connection = library.state().pool.get().await.unwrap();
        connection
            .execute(
                "INSERT INTO metron_issue_facts (external_identity_id, metron_issue_key, price) \
                 VALUES ($1, 7808002, 9.99)",
                &[&OTHER_IDENTITY_ID],
            )
            .await
            .unwrap();
    }
    let forbidden = library
        .get(&format!("/api/v2/issues/{other_issue}/metron"))
        .await;
    assert_eq!(forbidden.status, StatusCode::NOT_FOUND, "{}", forbidden.body);

    // Opening a comic reads ComicVine facts and Metron facts together inside
    // the 1,000-series fixture's 100 KB per-action budget (#7616).
    let comicvine = library
        .get(&format!("/api/v2/issues/{}/comicvine", issue_ids[1]))
        .await;
    assert_eq!(comicvine.status, StatusCode::OK, "{}", comicvine.body);
    assert_eq!(facts.snapshot.loads, 0);
    let total = facts.snapshot.bytes + facts.body.to_string().len() as u64
        + comicvine.snapshot.bytes
        + comicvine.body.to_string().len() as u64;
    assert!(total <= READ_ONCE_BYTE_BUDGET, "{total} bytes for comic details");
}
