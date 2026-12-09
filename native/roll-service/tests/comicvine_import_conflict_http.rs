#![allow(clippy::unwrap_used, clippy::expect_used)]
//! PostgreSQL-backed HTTP regressions for CBL single-issue import conflicts,
//! issue #6491: adding an issue whose series the reader already owns must name
//! the owned thread and issue instead of silently creating a duplicate.
//!
//! The reconciled contract with #6417: a confirmed ComicVine volume on exactly
//! one owned thread still joins that thread when the requested number is free,
//! an occupied number answers a structured 409 that names the thread/issue, a
//! title-equivalent series without a volume mapping is also a structured 409,
//! and only a genuinely different series creates a new thread.
//! Requires `RUST_ROLL_TEST_DATABASE_URL` (a disposable local database).

#[allow(dead_code)]
mod comicvine_v2_support;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use comicpile_roll_service::AppState;
use comicvine_v2_support::*;
use serde_json::{json, Value};
use std::sync::Arc;

/// A pooled connection after the shared harness provisioned the canonical
/// schema from `RUST_ROLL_TEST_DATABASE_URL`. Asking for the URL here keeps a
/// missing database a clear setup failure instead of a confusing first-request
/// panic, and keeps this suite visible to the native route DB-test guard.
async fn db(state: &Arc<AppState>) -> Conn {
    let _url = comicpile_roll_service::test_support::database_url().await;
    state.pool.get().await.unwrap()
}

/// Confirm one ComicVine series identity on an owned thread.
async fn series_mapping(conn: &Conn, thread_id: i32, volume_id: i32) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'series', $1, '{}'::json, NOW(), NOW()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = NOW() RETURNING id",
            &[&volume_id.to_string()],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings \
            (thread_id, external_identity_id, status, evidence_source, confidence, \
             created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_series_import', 1.0, NOW(), NOW())",
        &[&thread_id, &identity],
    )
    .await
    .unwrap();
}

/// Map an exact ComicVine issue identity to an owned issue.
async fn issue_identity(conn: &Conn, issue_id: i32, comicvine_issue_id: i32) {
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities \
                (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES ('comicvine', 'issue', $1, '{}'::json, NOW(), NOW()) \
             ON CONFLICT ON CONSTRAINT uq_external_identity_provider_entity \
             DO UPDATE SET updated_at = NOW() RETURNING id",
            &[&comicvine_issue_id.to_string()],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings \
            (issue_id, external_identity_id, status, evidence_source, confidence, \
             evidence_json, created_at, updated_at) \
         VALUES ($1, $2, 'confirmed', 'comicvine_issue_import', 1.0, '{}'::json, NOW(), NOW())",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
}

/// The reported Gambit case: volume 9111 is confirmed on the existing thread
/// and issue #5 is already there, so the import must explain the conflict and
/// name the exact thread/issue instead of creating a second Gambit.
#[tokio::test]
async fn import_issue_occupied_number_in_confirmed_volume_thread_conflicts() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-occupied").await;
    set_key(false);
    let conn = db(&state).await;
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing_issue = issue(&conn, existing_thread, "5", 1).await;
    series_mapping(&conn, existing_thread, 9111).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999)", "comicvine_issue_id": 66893,
                "comicvine_volume_id": 9111, "issue_number": "5"
            })),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    // #6417 join contract.
    assert_eq!(detail["code"], "issue_number_conflict");
    assert_eq!(detail["thread_id"], existing_thread);
    assert_eq!(detail["thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["issue_number"], "5");
    assert_eq!(detail["existing_issue_id"], existing_issue);
    // #6491 open-existing contract consumed by the CBL Add dialog.
    assert_eq!(detail["existing_thread_id"], existing_thread);
    assert_eq!(detail["existing_thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["existing_issue_number"], "5");
    assert_ne!(
        detail["message"],
        format!("Issue number 5 already exists in thread {existing_thread}")
    );

    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "a conflict must not create a duplicate series");
    let issues: i64 = conn
        .query_one(
            "SELECT count(*) FROM issues WHERE thread_id = $1",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(issues, 1, "a conflict must write nothing");
}

/// A volume confirmed on one owned thread still joins for a free issue number
/// on the reconciled head (#6417): no duplicate, no conflict.
#[tokio::test]
async fn import_issue_joins_confirmed_volume_thread_for_a_free_number() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-join").await;
    set_key(false);
    let conn = db(&state).await;
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    issue(&conn, existing_thread, "5", 1).await;
    series_mapping(&conn, existing_thread, 9111).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999)", "comicvine_issue_id": 66894,
                "comicvine_volume_id": "4050-9111", "issue_number": "6"
            })),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    assert_eq!(body["thread_id"], existing_thread);
    let numbers: Vec<String> = conn
        .query(
            "SELECT issue_number FROM issues WHERE thread_id = $1 ORDER BY position",
            &[&existing_thread],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(numbers, ["5", "6"]);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1, "the join must not create a second series");
}

/// The unmapped Astonishing X-Men case: no confirmed volume, but an equivalent
/// owned title (including the CBL prefix) is a conflict; a different launch
/// year is still creatable.
#[tokio::test]
async fn import_issue_title_fallback_prevents_unmapped_duplicates() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-title").await;
    set_key(false);
    let conn = db(&state).await;
    let first = thread(&conn, user_id, "CBL: Astonishing X-Men (1999)").await;
    let first_issue = issue(&conn, first, "1", 1).await;
    let second = thread(&conn, user_id, "Astonishing X-Men (1999)").await;
    issue(&conn, second, "1", 1).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men (1999)", "comicvine_issue_id": 105554,
                "comicvine_volume_id": 9112, "issue_number": "1"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "duplicate_issue_number");
    assert_eq!(body["detail"]["existing_thread_id"], first);
    assert_eq!(
        body["detail"]["existing_thread_title"],
        "CBL: Astonishing X-Men (1999)"
    );
    assert_eq!(body["detail"]["existing_issue_id"], first_issue);
    assert_eq!(body["detail"]["existing_issue_number"], "1");

    // A title-equivalent series whose number is free names the series instead
    // of inventing a duplicate.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men (1999)", "comicvine_issue_id": 105556,
                "comicvine_volume_id": 9112, "issue_number": "7"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    assert_eq!(body["detail"]["code"], "duplicate_series");
    assert_eq!(body["detail"]["existing_thread_id"], first);
    assert_eq!(body["detail"]["existing_issue_id"], serde_json::Value::Null);

    // A genuinely different launch year remains creatable.
    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Astonishing X-Men (2004)", "comicvine_issue_id": 105555,
                "comicvine_volume_id": 9113, "issue_number": "1"
            })),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body:?}");
    let new_thread = body["thread_id"].as_i64().unwrap() as i32;
    assert_ne!(new_thread, first);
    assert_ne!(new_thread, second);
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 3, "only the different launch year was created");
}

/// An already-mapped ComicVine issue stays a structured 409 and, for a CBL
/// caller that supplied the volume, names the owned thread and issue.
#[tokio::test]
async fn import_issue_duplicate_identity_names_the_owned_thread() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-imp-identity").await;
    set_key(false);
    let conn = db(&state).await;
    let existing_thread = thread(&conn, user_id, "CBL: Gambit (1999)").await;
    let existing_issue = issue(&conn, existing_thread, "5", 1).await;
    series_mapping(&conn, existing_thread, 9111).await;
    issue_identity(&conn, existing_issue, 66893).await;

    let (status, body) = send(
        &state,
        call(
            "POST",
            "/api/v2/comicvine/issues:import",
            &token,
            &csrf,
            Some(json!({
                "title": "Gambit (1999)", "comicvine_issue_id": 66893,
                "comicvine_volume_id": 9111, "issue_number": "5"
            })),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::CONFLICT, "{body:?}");
    let detail = &body["detail"];
    assert_eq!(detail["code"], "duplicate_physical_issue");
    assert_eq!(detail["existing_issue_id"], existing_issue);
    assert_eq!(detail["existing_thread_id"], existing_thread);
    assert_eq!(detail["existing_thread_title"], "CBL: Gambit (1999)");
    assert_eq!(detail["existing_issue_number"], "5");
}

/// Two CBL adds of the same volume serialize on the reader's queue lock: the
/// first creates the series and the second names it as an occupied-number
/// conflict instead of creating a duplicate.
#[tokio::test]
async fn concurrent_imports_of_the_same_volume_do_not_duplicate_it() {
    let (state, token, csrf, user_id, _guard) = setup_user_with("cvv2-imp-race", 8, None).await;
    set_key(false);
    let mut holder = db(&state).await;
    let tx = hold_queue_lock(&mut holder, user_id).await;
    let imports: Vec<Pending> = [9661, 9662]
        .into_iter()
        .map(|cv| {
            spawn_send(
                &state,
                call(
                    "POST",
                    "/api/v2/comicvine/issues:import",
                    &token,
                    &csrf,
                    Some(json!({
                        "title": "Concurrent X-Men (2000)", "comicvine_issue_id": cv,
                        "comicvine_volume_id": 9660, "issue_number": "1"
                    })),
                ),
            )
        })
        .collect();
    wait_for_queue_lock_waiters(&tx, user_id, 2, &[&imports[0], &imports[1]]).await;
    tx.commit().await.unwrap();
    drop(holder);

    let mut responses = Vec::new();
    for import in imports {
        responses.push(import.await.unwrap());
    }
    let first = responses.remove(0);
    let second = responses.remove(0);
    let (created, refused) = match (first.0, second.0) {
        (StatusCode::CREATED, StatusCode::CONFLICT) => (first.1, second.1),
        (StatusCode::CONFLICT, StatusCode::CREATED) => (second.1, first.1),
        statuses => {
            panic!("expected one create and one conflict, got {statuses:?}: {first:?} {second:?}")
        }
    };
    assert_eq!(refused["detail"]["code"], "issue_number_conflict");
    // The early conflict check names `existing_thread_id`; the canonical
    // handler that wins the lock after it names the same thread as `thread_id`.
    let created_thread = created["thread_id"].as_i64().unwrap();
    let named_thread = refused["detail"]["existing_thread_id"]
        .as_i64()
        .or_else(|| refused["detail"]["thread_id"].as_i64());
    assert_eq!(named_thread, Some(created_thread));
    let conn = db(&state).await;
    let threads: i64 = conn
        .query_one(
            "SELECT count(*) FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(threads, 1);
}

type Pending = tokio::task::JoinHandle<(StatusCode, Value)>;

/// Deterministic signal that `expected` requests are blocked on the reader's
/// queue advisory lock: poll `pg_locks` for ungranted waiters on that exact
/// key. No sleeps or deadlines. A writer that skips the queue lock never
/// becomes a waiter and instead runs to completion, which fails the test
/// immediately instead of hanging it.
async fn wait_for_queue_lock_waiters(
    tx: &deadpool_postgres::Transaction<'_>,
    user_id: i32,
    expected: i64,
    pending: &[&Pending],
) {
    loop {
        let waiting: i64 = tx
            .query_one(
                "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
                 AND classid = 699001 AND objid = $1::int4::oid \
                 AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
                &[&user_id],
            )
            .await
            .unwrap()
            .get(0);
        if waiting >= expected {
            return;
        }
        assert!(
            pending.iter().all(|handle| !handle.is_finished()),
            "a writer finished while the reader's queue lock was held: it never took the queue lock"
        );
        tokio::task::yield_now().await;
    }
}

async fn hold_queue_lock(conn: &mut Conn, user_id: i32) -> deadpool_postgres::Transaction<'_> {
    let tx = conn.transaction().await.unwrap();
    tx.execute(
        "SELECT pg_advisory_xact_lock($1, $2)",
        &[&699001_i32, &user_id],
    )
    .await
    .unwrap();
    tx
}

fn spawn_send(state: &Arc<AppState>, request: Request<Body>) -> Pending {
    let state = state.clone();
    tokio::spawn(async move { send(&state, request).await })
}
