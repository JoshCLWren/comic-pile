//! #8381 parity: the SQL-backed discovery loader returns the same response as
//! the library path it replaces (`load_library` + `build_discoveries`) on the
//! same fixture. The seed exercises the contract the loader must preserve:
//! duplicate canonical editions (#6241 dedupe with canonical-wins rating and
//! timestamp folding, read-state folding), latest-effective re-ratings
//! (`LIBRARY_RATINGS`), manual credits, mixed headline/non-headline roles, a
//! rated issue without creator metadata (honest coverage), small samples below
//! the reliable minimum, identical-stat twins (ordering ties) and an empty
//! reader. Catalog-link evidence (#7630) is grouped by the shared
//! `creators_v2_identity::DEDUPE` contract and is covered by the coverage and
//! library guards, so this fixture keeps the direct-mapping shape.
//!
//! Requires `RUST_ROLL_TEST_DATABASE_URL` and hard-fails without it.

use super::super::{
    discovery::build_discoveries, discovery_loader::load_discoveries, library::LibraryScope,
    library_load::load_library,
};
use crate::test_support;
use serde_json::{json, Value};

const OWNER: i32 = 98381;
const EMPTY_READER: i32 = 98382;

/// One issue row: (id, thread_id, issue_number, status).
fn issues() -> [(i64, i64, &str, &str); 11] {
    [
        (9838101, 983810, "1", "unread"),
        (9838102, 983810, "2", "unread"),
        (9838103, 983810, "3", "unread"),
        (9838104, 983810, "4", "unread"),
        (9838105, 983810, "5", "unread"),
        (9838106, 983810, "6", "unread"),
        (9838111, 983811, "1", "unread"),
        (9838112, 983811, "2", "unread"),
        (9838113, 983811, "3", "unread"),
        (9838114, 983811, "4", "unread"),
        (9838121, 983810, "8", "unread"),
    ]
}

/// One confirmed comicvine identity: (identity id, external id, creator list).
fn identities() -> [(i64, &str, Value); 9] {
    let writer = |day: u32| {
        json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])
            .to_string()
            + &format!(" /* {day} */")
    };
    let _ = writer;
    [
        (9838201, "9838201", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838202, "9838202", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838203, "9838203", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838204, "9838204", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838205, "9838205", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838206, "9838206", json!([{"id": 9838101, "name": "Parity Writer", "role": "writer"}])),
        (9838211, "9838211", json!([{"id": 9838102, "name": "Parity Artist", "role": "artist"}])),
        (9838213, "9838213", json!([{"id": 9838108, "name": "Parity Twin A", "role": "writer"}])),
        (9838221, "9838221", json!([{"id": 9838103, "name": "Parity Dup", "role": "writer"}])),
    ]
}

/// Issue -> elected identity mappings (confirmed comicvine). Issue 9838112 is
/// deliberately unmapped (rated without creator metadata) and 9838114 maps to
/// twin B's identity 9838214, declared below with its own insert.
fn mappings() -> [(i64, i64); 10] {
    [
        (9838101, 9838201),
        (9838102, 9838202),
        (9838103, 9838203),
        (9838104, 9838204),
        (9838105, 9838205),
        (9838106, 9838206),
        (9838111, 9838211),
        (9838113, 9838213),
        (9838114, 9838214),
        (9838121, 9838221),
    ]
}

/// Dated rate events: (issue_id, rating, timestamp). Issue 9838111 is re-rated
/// (latest wins) and 9838121/9838122 are the duplicate canonical pair whose
/// suppressed copy carries a later rating that must lose to the canonical.
fn ratings() -> [(i64, f64, &str); 14] {
    [
        (9838101, 2.0, "2026-01-01T00:00:00Z"),
        (9838102, 2.5, "2026-01-02T00:00:00Z"),
        (9838103, 3.0, "2026-01-03T00:00:00Z"),
        (9838104, 4.0, "2026-01-04T00:00:00Z"),
        (9838105, 4.5, "2026-01-05T00:00:00Z"),
        (9838106, 5.0, "2026-01-06T00:00:00Z"),
        (9838111, 2.0, "2026-01-07T00:00:00Z"),
        (9838111, 5.0, "2026-01-08T00:00:00Z"),
        (9838112, 3.0, "2026-01-09T00:00:00Z"),
        (9838113, 4.0, "2026-03-01T00:00:00Z"),
        (9838114, 4.0, "2026-03-01T00:00:00Z"),
        (9838121, 4.0, "2026-02-01T00:00:00Z"),
        (9838122, 1.0, "2026-02-02T00:00:00Z"),
        (9838121, 4.0, "2026-02-01T00:00:00Z"),
    ]
}

#[tokio::test]
async fn discovery_loader_matches_the_library_response_on_a_representative_fixture() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = crate::db::checkout(&state).await.expect("parity connection");

    conn.batch_execute(
        "INSERT INTO users (id, username) VALUES (98381, 'discovery-parity')
         ON CONFLICT (id) DO NOTHING;
         INSERT INTO users (id, username) VALUES (98382, 'discovery-parity-empty')
         ON CONFLICT (id) DO NOTHING;
         INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
         VALUES (983810, 98381, 'Parity Series One', 0, 1, 'active', 20),
                (983811, 98381, 'Parity Series Two', 0, 2, 'active', 20)
         ON CONFLICT (id) DO NOTHING;
         INSERT INTO thread_manual_credits (thread_id, name, role, person_comicvine_id, \"position\")
         VALUES (983811, 'Parity Manual', 'writer', NULL, 0)
         ON CONFLICT DO NOTHING;",
    )
    .await
    .expect("seed base");

    for (issue_id, thread_id, number, status) in issues() {
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES ($1, $2, $3, $4, NOW(), $1)
             ON CONFLICT (id) DO NOTHING",
            &[&issue_id, &thread_id, &number, &status],
        )
        .await
        .expect("seed issue");
    }
    // The duplicate canonical pair: 9838122 shares identity 9838221 with
    // 9838121 and is the read copy; 9838121 stays unread.
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
         VALUES (9838122, 983810, '9', 'read', NOW(), 9838122)
         ON CONFLICT (id) DO NOTHING",
        &[&],
    )
    .await
    .expect("seed duplicate issue");

    for (identity_id, external_id, credits) in identities() {
        conn.execute(
            "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1::int, 'comicvine', 'issue', $2::text, $3::text::json, NOW(), NOW())
             ON CONFLICT (id) DO UPDATE SET metadata_json = EXCLUDED.metadata_json, updated_at = NOW()",
            &[&identity_id, &external_id, &credits.to_string()],
        )
        .await
        .expect("seed identity");
    }
    conn.execute(
        "INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
         VALUES (9838214, 'comicvine', 'issue', '9838214',
                 '{\"creator_credits\": [{\"id\": 9838109, \"name\": \"Parity Twin B\", \"role\": \"writer\"}]}'::json,
                 NOW(), NOW())
         ON CONFLICT (id) DO UPDATE SET metadata_json = EXCLUDED.metadata_json, updated_at = NOW()",
        &[&],
    )
    .await
    .expect("seed twin B identity");

    for (issue_id, identity_id) in mappings() {
        conn.execute(
            "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES ($1, $2, 'confirmed', NOW(), NOW())
             ON CONFLICT (issue_id, external_identity_id) DO NOTHING",
            &[&issue_id, &identity_id],
        )
        .await
        .expect("seed mapping");
    }
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at)
         VALUES (9838122, 9838221, 'confirmed', NOW(), NOW())
         ON CONFLICT (issue_id, external_identity_id) DO NOTHING",
        &[&],
    )
    .await
    .expect("seed duplicate mapping");

    for (issue_id, rating, timestamp) in ratings() {
        conn.execute(
            "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
             SELECT 'rate', $3::timestamptz, i.thread_id, i.id, $2, 98381
             FROM issues i WHERE i.id = $1",
            &[&issue_id, &rating, &timestamp],
        )
        .await
        .expect("seed rating");
    }
    drop(conn);

    // The library path this loader replaces.
    let library = load_library(&state, OWNER, LibraryScope::Full, false)
        .await
        .expect("library load");
    let expected = build_discoveries(&library);

    // The SQL-backed loader under test.
    let actual = load_discoveries(&state, OWNER)
        .await
        .expect("discovery load");

    let expected_json = serde_json::to_value(&expected).expect("serialize expected");
    let actual_json = serde_json::to_value(&actual).expect("serialize actual");
    assert_eq!(
        actual_json, expected_json,
        "the SQL discovery loader must return the library response verbatim"
    );

    // An empty reader stays empty and identical on both paths.
    let empty_library = load_library(&state, EMPTY_READER, LibraryScope::Full, false)
        .await
        .expect("empty library load");
    let expected_empty = build_discoveries(&empty_library);
    let actual_empty = load_discoveries(&state, EMPTY_READER)
        .await
        .expect("empty discovery load");
    assert_eq!(
        serde_json::to_value(&actual_empty).expect("serialize empty actual"),
        serde_json::to_value(&expected_empty).expect("serialize empty expected"),
        "the empty reader must agree on both paths"
    );
    let empty_views = actual_empty.views.as_array().expect("empty views");
    assert_eq!(empty_views.len(), 7, "the empty response keeps all seven views");
    assert!(
        empty_views.iter().all(|view| view["entries"]
            .as_array()
            .map(|entries| entries.is_empty())
            .unwrap_or(false)),
        "the empty response carries no entries"
    );
}