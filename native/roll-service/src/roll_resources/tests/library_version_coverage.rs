//! #8403: one cheap read returns the reader's library version, and every table
//! a library, queue, reading-list, creator or comic-wall read uses moves it.
use super::{Fixture, STORED_EPOCH};
use crate::db;
use axum::http::StatusCode;
use deadpool_postgres::Object;

const VERSION: &str = "/api/v2/libraryVersion";

/// Rows the cases below hang on, written before any version is read.
const SHARED_ROWS: &str = "
    INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES (9001, 'comicvine', 'issue', '9001', '{}', NOW(), NOW()),
           (9002, 'comicvine', 'series', '9002', '{}', NOW(), NOW());
    INSERT INTO custom_cbl_lists (id, user_id, name, created_at, updated_at)
    VALUES (900, 1, 'Event order', NOW(), NOW());
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (900, 'repo', 'sha', NOW(), NOW(), NOW());
    INSERT INTO dependency_groups (id, user_id, name, created_at)
    VALUES (900, 1, 'Crossover', NOW());
    INSERT INTO reading_orders (id, name, user_id) VALUES (900, 'Order', 1);
";

/// Each writer family, in an order that satisfies the foreign keys.
const WRITERS: &[(&str, &str)] = &[
    (
        "release import",
        "INSERT INTO issues (id, thread_id, position, status, issue_number, created_at)
         VALUES (101, 10, 2, 'unread', '2', NOW())",
    ),
    (
        "ComicVine issue cache",
        "INSERT INTO comicvine_issues (external_identity_id, comicvine_id, name)
         VALUES (9001, 9001, 'First')
         ON CONFLICT (external_identity_id) DO UPDATE SET name = 'First'",
    ),
    (
        "ComicVine volume cache",
        "INSERT INTO comicvine_volumes (external_identity_id, comicvine_id, name)
         VALUES (9002, 9002, 'Volume')
         ON CONFLICT (external_identity_id) DO UPDATE SET name = 'Volume'",
    ),
    (
        "ComicVine person",
        "INSERT INTO comicvine_entities (kind, comicvine_id, name) VALUES ('person', 77, 'A Writer')",
    ),
    (
        "ComicVine credit",
        "INSERT INTO comicvine_issue_entities
             (issue_external_identity_id, kind, comicvine_id, role, ordinal)
         VALUES (9001, 'person', 77, 'writer', 0)",
    ),
    (
        "Metron facts",
        "INSERT INTO metron_issue_facts (external_identity_id, metron_issue_key, page_count)
         VALUES (9001, 5, 32)",
    ),
    (
        "manual credit",
        "INSERT INTO thread_manual_credits (thread_id, name, position) VALUES (10, 'Someone', 0)",
    ),
    (
        "publication status",
        "INSERT INTO series_publication_status (thread_id, external_identity_id, match_state)
         VALUES (10, 9002, 'none')",
    ),
    (
        "snooze",
        "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
         VALUES (1, 10, NOW() + interval '1 day')",
    ),
    (
        "queue exclusion",
        "INSERT INTO queue_exclusion_groups (user_id, source_kind, source_name)
         VALUES (1, 'crossover', 'Event')",
    ),
    (
        "source list",
        "INSERT INTO cbl_source_lists
             (id, source_id, source_path, name, content_hash, revision_sha, active,
              created_at, updated_at)
         VALUES (900, 900, 'a.cbl', 'Source', 'hash', 'sha', true, NOW(), NOW())",
    ),
    (
        "source link",
        "INSERT INTO custom_cbl_source_links
             (user_id, cbl_source_list_id, custom_cbl_list_id, source_revision_sha,
              source_content_hash, created_at, updated_at)
         VALUES (1, 900, 900, 'sha', 'hash', NOW(), NOW())",
    ),
    (
        "abandoned reading list",
        "INSERT INTO reading_abandonment_operations (user_id, list_id, mode, status, scope_hash)
         VALUES (1, 900, 'whole_list', 'committed', 'scope')",
    ),
    (
        "dependency group",
        "UPDATE dependency_groups SET name = 'Renamed' WHERE id = 900",
    ),
    (
        "dependency group thread",
        "INSERT INTO dependency_group_memberships (group_id, thread_id) VALUES (900, 10)",
    ),
    (
        "dependency group issue",
        "INSERT INTO dependency_group_memberships (group_id, issue_id) VALUES (900, 100)",
    ),
    (
        "reading order",
        "UPDATE reading_orders SET name = 'Renamed' WHERE id = 900",
    ),
    (
        "reading order item",
        "INSERT INTO reading_order_items (reading_order_id, thread_id, position)
         VALUES (900, 10, 0)",
    ),
    (
        "hand metadata fix",
        "INSERT INTO issue_metadata_corrections
             (issue_id, field_name, canonical_value, provenance, created_by, created_at, updated_at)
         VALUES (100, 'title', 'Fixed', 'reader', 1, NOW(), NOW())",
    ),
];

/// A refresh that only re-stamps a time shows a reader nothing new.
const RESTAMPS: &[(&str, &str)] = &[
    (
        "ComicVine refresh",
        "UPDATE comicvine_issues SET refreshed_at = NOW() + interval '1 hour'",
    ),
    (
        "Metron refresh",
        "UPDATE metron_issue_facts SET refreshed_at = NOW() + interval '1 hour'",
    ),
    (
        "publication re-check",
        "UPDATE series_publication_status
         SET checked_at = NOW() + interval '1 hour', updated_at = NOW() + interval '1 hour'",
    ),
    (
        "source re-ingest",
        "UPDATE cbl_source_lists SET updated_at = NOW() + interval '1 hour'",
    ),
];

async fn run(fixture: &Fixture, sql: &str) {
    let connection = db::checkout(&fixture.state).await.expect("writer connection");
    connection.batch_execute(sql).await.expect(sql);
    drop(Object::take(connection));
}

async fn version(fixture: &Fixture, token: &str) -> i64 {
    let (status, headers, body) = fixture.get_raw(VERSION, Some(token)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(headers["cache-control"], "no-store");
    assert!(body["as_of"].as_str().is_some_and(|day| day.len() == 10));
    body["version"].as_i64().expect("version")
}

#[tokio::test]
async fn every_library_writer_moves_the_version() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    run(&fixture, SHARED_ROWS).await;
    for (writer, sql) in WRITERS {
        let before = version(&fixture, &token).await;
        run(&fixture, sql).await;
        assert!(
            version(&fixture, &token).await > before,
            "{writer} must move the library version"
        );
    }
    for (writer, sql) in RESTAMPS {
        let before = version(&fixture, &token).await;
        run(&fixture, sql).await;
        assert_eq!(
            version(&fixture, &token).await,
            before,
            "{writer} must keep the library version"
        );
    }
}

#[tokio::test]
async fn another_readers_write_keeps_this_readers_version() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let token = fixture.token("reader-one", "reader-one-jti", STORED_EPOCH);
    let before = version(&fixture, &token).await;
    run(
        &fixture,
        "INSERT INTO thread_manual_credits (thread_id, name, position) VALUES (110, 'Other', 0);
         INSERT INTO queue_exclusion_groups (user_id, source_kind, source_name)
         VALUES (2, 'crossover', 'Theirs');
         INSERT INTO thread_snoozes (user_id, thread_id, snoozed_until)
         VALUES (2, 110, NOW() + interval '1 day')",
    )
    .await;
    assert_eq!(version(&fixture, &token).await, before);
}

#[tokio::test]
async fn the_version_needs_a_valid_session() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let (status, _, _) = fixture.get_raw(VERSION, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
