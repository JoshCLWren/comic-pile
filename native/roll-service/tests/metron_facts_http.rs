#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7808: Metron publishing facts ride on the one owner-scoped comic-details
//! read, bounded and inside the 100 KB per-action budget (#7616).
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

#[path = "support/snapshot_loads.rs"]
mod snapshot_loads;

use axum::http::StatusCode;
use comicpile_roll_service::{metron_facts::MAX_RELATED_IDS, test_support};
use snapshot_loads::{Library, READ_ONCE_BYTE_BUDGET};

const IDENTITY_ID: i32 = 9_100_001;
const OTHER_IDENTITY_ID: i32 = 9_100_002;

async fn seed_identity(
    library: &Library,
    issue_id: i32,
    identity_id: i32,
    external_id: &str,
    metadata: &str,
) {
    let connection = library.state().pool.get().await.unwrap();
    connection
        .execute(
            "INSERT INTO external_identities \
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ($1, 'comicvine', 'issue', $2, $3::text::json, NOW(), NOW())",
            &[&identity_id, &external_id, &metadata],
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
async fn comic_details_include_bounded_owner_scoped_metron_facts_within_budget() {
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

    // The first issue has a ComicVine identity but no Metron facts: the field
    // is omitted rather than rendering an empty row.
    let metadata = r#"{"name":"Snapshot Issue","issue_number":"1","creator_credits":[]}"#;
    seed_identity(&library, issue_ids[0], 9_100_003, "4000-7808000", metadata).await;
    let missing = library
        .get(&format!("/api/v2/issues/{}/comicvine", issue_ids[0]))
        .await;
    assert_eq!(missing.status, StatusCode::OK, "{}", missing.body);
    assert!(missing.body.get("metron").is_none());

    // The second issue has a full Metron fact set, including a leading-zero
    // barcode and more variant/reprint ids than one response may ship.
    seed_identity(
        &library,
        issue_ids[1],
        IDENTITY_ID,
        "4000-7808001",
        metadata,
    )
    .await;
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
        connection
            .execute(
                "INSERT INTO metron_issue_variants (external_identity_id, variant_metron_issue_id) \
                 SELECT $1, 9000 + n FROM generate_series(1, 150) AS n",
                &[&IDENTITY_ID],
            )
            .await
            .unwrap();
        connection
            .execute(
                "INSERT INTO metron_issue_reprints (external_identity_id, reprint_metron_issue_id) \
                 SELECT $1, 9100 + n FROM generate_series(1, 150) AS n",
                &[&IDENTITY_ID],
            )
            .await
            .unwrap();
    }

    let comic = library
        .get(&format!("/api/v2/issues/{}/comicvine", issue_ids[1]))
        .await;
    assert_eq!(comic.status, StatusCode::OK, "{}", comic.body);
    let facts = &comic.body["metron"];
    assert_eq!(facts["metron_issue_id"], 7_808_001);
    assert_eq!(facts["price"], "3.99");
    assert_eq!(facts["page_count"], 32);
    assert_eq!(facts["barcode"], "001234567890");
    let variants = facts["variants"].as_array().unwrap();
    let reprints = facts["reprints"].as_array().unwrap();
    assert_eq!(variants.len(), MAX_RELATED_IDS);
    assert_eq!(variants[0], 9001);
    assert_eq!(variants[99], 9100);
    assert_eq!(reprints.len(), MAX_RELATED_IDS);
    assert_eq!(reprints[0], 9101);
    assert_eq!(reprints[99], 9200);

    // Another reader's comic with Metron facts is never visible: 404, not the
    // existence of their metadata or Metron sidecar.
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
    seed_identity(
        &library,
        other_issue,
        OTHER_IDENTITY_ID,
        "4000-7808002",
        metadata,
    )
    .await;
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
        .get(&format!("/api/v2/issues/{other_issue}/comicvine"))
        .await;
    assert_eq!(
        forbidden.status,
        StatusCode::NOT_FOUND,
        "{}",
        forbidden.body
    );

    // One comic-details request on the 1,000-series fixture stays inside the
    // deterministic 100 KB per-action budget (#7616).
    comic.snapshot.assert_read_once();
    let total = comic.snapshot.bytes + comic.body.to_string().len() as u64;
    assert!(
        total <= READ_ONCE_BYTE_BUDGET,
        "{total} bytes for comic details"
    );
}
