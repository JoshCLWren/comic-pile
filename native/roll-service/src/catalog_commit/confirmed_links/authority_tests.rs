//! Authority regressions for re-confirming global ComicVine links (#6518).
//!
//! A reader keeps their personal links, but re-confirming an unlinked global
//! decision is reserved for an enabled editor that outranks the recorded
//! decider. These tests drive `confirmed_links::persist` directly against
//! PostgreSQL; the HTTP layer is covered by the correction authority suite.

use super::*;

const SERIES_IDENTITY: i32 = 10;
const ISSUE_IDENTITY: i32 = 100;
const SERIES_MAPPING: i32 = 10;
const ISSUE_MAPPING: i32 = 100;

/// Users: 1 editor, 2 ordinary reader, 3 junior editor, 4 disabled admin.
/// Every user owns a thread/issue whose personal ComicVine link is confirmed;
/// the shared series and issue decisions are unlinked (unresolved) by user 1.
async fn seed(connection: &tokio_postgres::Client) {
    connection
        .batch_execute(
            r#"INSERT INTO users (id, username, created_at, is_admin, can_edit_comicvine) VALUES
                 (1, 'authority-editor', now(), true, true),
                 (2, 'authority-reader', now(), false, false),
                 (3, 'authority-junior-editor', now(), true, true),
                 (4, 'authority-disabled-admin', now(), true, false);
               INSERT INTO threads
                   (id, user_id, title, issues_remaining, queue_position, status,
                    total_issues, created_at, is_blocked, is_test, manual_creator_credits,
                    queue_position_is_manual)
               VALUES (10, 2, 'Reader Series', 1, 1, 'active', 1, now(), false, false, '[]', false),
                      (11, 1, 'Editor Series', 1, 1, 'active', 1, now(), false, false, '[]', false),
                      (12, 3, 'Junior Series', 1, 1, 'active', 1, now(), false, false, '[]', false),
                      (13, 4, 'Disabled Series', 1, 1, 'active', 1, now(), false, false, '[]', false);
               INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                 (100, 10, '1', 'unread', now(), 1),
                 (101, 11, '1', 'unread', now(), 1),
                 (102, 12, '1', 'unread', now(), 1),
                 (103, 13, '1', 'unread', now(), 1);
               INSERT INTO external_identities
                   (id, provider, entity_type, external_id, external_url, metadata_json, created_at, updated_at)
               VALUES (10, 'comicvine', 'series', '10', 'https://comicvine.example/series-10',
                       '{"name":"Authority Series","publisher":{"id":9,"name":"Publisher"}}'::jsonb, now(), now()),
                      (100, 'comicvine', 'issue', 'issue-100', 'https://comicvine.example/issue-100',
                       '{"name":"Authority Issue","volume":{"id":10,"name":"Authority Series"},"issue_number":"1"}'::jsonb, now(), now());
               INSERT INTO issue_external_identity_mappings
                   (issue_id, external_identity_id, status, evidence_source, confidence, created_at, updated_at, evidence_json)
               VALUES (100, 100, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb),
                      (101, 100, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb),
                      (102, 100, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb),
                      (103, 100, 'confirmed', 'test', 1.0, now(), now(), '{}'::jsonb);
               INSERT INTO global_comicvine_series_mappings
                   (id, identity_key, external_identity_id, edition_key, publisher_key, volume_key,
                    status, provenance_source, decided_by_user_id, decided_at)
               VALUES (10, 'identity:comicvine:series:10', 10, 'series-edition:comicvine:10',
                       '', '10', 'unresolved', 'manual_unlink', 1, now());
               INSERT INTO global_comicvine_issue_mappings
                   (id, identity_key, external_identity_id, edition_key, series_mapping_id,
                    publisher_key, volume_key, issue_number_key, status, provenance_source,
                    decided_by_user_id, decided_at)
               VALUES (100, 'identity:comicvine:issue:issue-100', 100,
                       'issue-edition:comicvine:issue-100', 10, '', '10', '1',
                       'unresolved', 'manual_unlink', 1, now());"#,
        )
        .await
        .expect("seed authority fixture");
}

async fn persist_for(
    connection: &mut tokio_postgres::Client,
    user_id: i32,
    thread_id: i32,
    issue_id: i32,
) {
    let tx = connection.transaction().await.expect("transaction");
    persist(
        &tx,
        user_id,
        "comicvine",
        SERIES_IDENTITY,
        &[thread_id],
        &[issue_id],
        &[ISSUE_IDENTITY],
    )
    .await
    .expect("persist keeps a protected decision instead of failing the personal link");
    tx.commit().await.expect("commit");
}

async fn series_decision(connection: &tokio_postgres::Client) -> (String, Option<i32>) {
    let row = connection
        .query_one(
            "SELECT status, decided_by_user_id FROM global_comicvine_series_mappings WHERE id = $1",
            &[&SERIES_MAPPING],
        )
        .await
        .expect("series decision");
    (row.get(0), row.get(1))
}

async fn issue_decision(connection: &tokio_postgres::Client) -> (String, Option<i32>) {
    let row = connection
        .query_one(
            "SELECT status, decided_by_user_id FROM global_comicvine_issue_mappings WHERE id = $1",
            &[&ISSUE_MAPPING],
        )
        .await
        .expect("issue decision");
    (row.get(0), row.get(1))
}

#[tokio::test]
async fn reader_recommit_cannot_restore_unlinked_global_mapping_and_editor_overrides() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let mut connection = crate::db::checkout(&state)
        .await
        .expect("database connection");
    seed(&connection).await;

    // An ordinary reader re-commits after the unlink: the personal link is
    // saved, but the shared decision and its provenance are left untouched.
    persist_for(&mut connection, 2, 10, 100).await;
    assert_eq!(
        series_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );
    assert_eq!(
        issue_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );

    // A disabled admin (is_admin without can_edit_comicvine) has no authority.
    persist_for(&mut connection, 4, 13, 103).await;
    assert_eq!(
        series_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );

    // An enabled editor with a higher numeric id cannot override user 1.
    persist_for(&mut connection, 3, 12, 102).await;
    assert_eq!(
        series_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );

    // User 1 wins and the decision records its actual decider.
    persist_for(&mut connection, 1, 11, 101).await;
    assert_eq!(
        series_decision(&connection).await,
        ("confirmed".to_owned(), Some(1))
    );
    assert_eq!(
        issue_decision(&connection).await,
        ("confirmed".to_owned(), Some(1))
    );

    // Only the issue decision is unlinked now. The confirmed series is reused,
    // but a reader or a higher-id editor must not restore the issue decision
    // that user 1 owns; user 1 may.
    connection
        .execute(
            "UPDATE global_comicvine_issue_mappings SET status = 'unresolved' WHERE id = $1",
            &[&ISSUE_MAPPING],
        )
        .await
        .expect("re-unlink issue decision");
    persist_for(&mut connection, 2, 10, 100).await;
    assert_eq!(
        issue_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );
    persist_for(&mut connection, 3, 12, 102).await;
    assert_eq!(
        issue_decision(&connection).await,
        ("unresolved".to_owned(), Some(1))
    );
    persist_for(&mut connection, 1, 11, 101).await;
    assert_eq!(
        issue_decision(&connection).await,
        ("confirmed".to_owned(), Some(1))
    );
}
