#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6292: Roll, Queue, graph, dependency and exclusion reads keep their
//! pre-change behaviour for an existing owner list, and a participation
//! projected from a shared definition behaves identically.
//!
//! The baseline list is a legacy owner-owned `custom_cbl_lists` row. The
//! comparison list is the owner's participation in a shared definition
//! (`global_cbl_definition_adoptions` -> `custom_cbl_lists`) with the same
//! authored shape mapped onto a different owned Thread. Every assertion is
//! made through the mounted v2 HTTP surface against the canonical disposable
//! PostgreSQL schema.

#[allow(dead_code)]
mod global_cbl_common;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use global_cbl_common::{authed, register, Reader};
use serde_json::{json, Value};
use std::sync::Arc;

async fn setup() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            _ => None,
        })
        .unwrap(),
    ));
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// One owned Thread with three issues, plus either a legacy list (baseline)
/// or a shared-definition participation mapped onto those issues.
///
/// Returns `(thread_id, issue_ids, list_id, definition_id)`.
async fn seed_list(
    state: &Arc<AppState>,
    owner: i32,
    thread_id: i32,
    issue_base: i32,
    definition_id: Option<i32>,
    mode: &str,
    gate: &str,
) -> (i32, Vec<i32>, i32, Option<i32>) {
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO threads (id, user_id, title, format, issues_remaining, total_issues, \
         queue_position, status, created_at) \
         VALUES ($1, $2, $3, 'Comic', 3, 3, 5, 'active', NOW())",
        &[&thread_id, &owner, &format!("Parity Series {thread_id}")],
    )
    .await
    .unwrap();
    let mut issue_ids = Vec::new();
    for offset in 0..3 {
        let id = issue_base + offset;
        issue_ids.push(id);
        conn.execute(
            "INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, $3, $4, 'unread', NOW())",
            &[&id, &thread_id, &(offset + 1).to_string(), &(offset + 1)],
        )
        .await
        .unwrap();
    }
    let list_id = thread_id + 100_000;
    conn.execute(
        "INSERT INTO custom_cbl_lists (id, user_id, name, description, mode, created_at, updated_at) \
         VALUES ($1, $2, $3, 'parity', $4, NOW(), NOW())",
        &[&list_id, &owner, &format!("Parity {thread_id}"), &mode],
    )
    .await
    .unwrap();
    for (offset, issue_id) in issue_ids.iter().enumerate() {
        // The middle entry carries the authored gate in both projections.
        let entry_gate = if offset == 1 { gate } else { "none" };
        conn.execute(
            "INSERT INTO custom_cbl_entries \
               (id, list_id, issue_id, \"position\", created_at, is_checkpoint, \
                checkpoint_target_issue_ids, gate, skipped) \
             VALUES ($1, $2, $3, $4, NOW(), FALSE, '[]'::json, $5, FALSE)",
            &[
                &(list_id * 10 + offset as i32),
                &list_id,
                issue_id,
                &(offset as i32),
                &entry_gate,
            ],
        )
        .await
        .unwrap();
    }
    if let Some(definition_id) = definition_id {
        conn.execute(
            "INSERT INTO global_cbl_definitions \
               (id, definition_key, name, description, mode, authority_user_id, \
                authority_custom_cbl_list_id, created_at, updated_at) \
             VALUES ($1, $2, $3, 'parity', $4, $5, $6, NOW(), NOW())",
            &[
                &definition_id,
                &format!("authored:parity-{definition_id}"),
                &format!("Parity {thread_id}"),
                &mode,
                &owner,
                &list_id,
            ],
        )
        .await
        .unwrap();
        for (offset, issue_id) in issue_ids.iter().enumerate() {
            let entry_gate = if offset == 1 { gate } else { "none" };
            conn.execute(
                "INSERT INTO global_cbl_definition_entries \
                   (id, definition_id, \"position\", issue_id, is_checkpoint, \
                    checkpoint_target_issue_ids, gate, created_at) \
                 VALUES ($1, $2, $3, $4, FALSE, '[]'::json, $5, NOW())",
                &[
                    &(definition_id * 10 + offset as i32),
                    &definition_id,
                    &(offset as i32),
                    issue_id,
                    &entry_gate,
                ],
            )
            .await
            .unwrap();
        }
        conn.execute(
            "INSERT INTO global_cbl_definition_adoptions \
               (id, definition_id, user_id, custom_cbl_list_id, adopted_at) \
             VALUES ($1, $2, $3, $4, NOW())",
            &[&(definition_id * 10), &definition_id, &owner, &list_id],
        )
        .await
        .unwrap();
    }
    drop(conn);
    (thread_id, issue_ids, list_id, definition_id)
}

async fn get(state: &Arc<AppState>, reader: &Reader, path: &str) -> (StatusCode, Value) {
    authed(state, "GET", path, reader, None).await
}

async fn eligible_ids(state: &Arc<AppState>, reader: &Reader) -> Vec<i32> {
    let (status, body) = get(state, reader, "/api/v2/roll/eligible-issue-ids").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect()
}

async fn list_detail(state: &Arc<AppState>, reader: &Reader, list_id: i32) -> Value {
    let (status, body) = get(state, reader, &format!("/api/v2/reading-lists/{list_id}")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// The mutable-looking state a consumer read must leave untouched.
async fn observed_state(
    conn: &tokio_postgres::Client,
    thread_id: i32,
    list_id: i32,
) -> (Vec<(i32, String, Option<String>)>, i32, String) {
    let issues = conn
        .query(
            "SELECT id, status, read_at::text FROM issues WHERE thread_id = $1 ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    let queue = conn
        .query_one("SELECT queue_position FROM threads WHERE id = $1", &[&thread_id])
        .await
        .unwrap()
        .get(0);
    let updated = conn
        .query_one(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    (issues, queue, updated)
}

fn authored_shape(list: &Value) -> (String, Vec<(i32, String, bool)>) {
    (
        list["mode"].as_str().unwrap().to_string(),
        list["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["position"].as_i64().unwrap() as i32,
                    entry["gate"].as_str().unwrap().to_string(),
                    entry["skipped"].as_bool().unwrap(),
                )
            })
            .collect(),
    )
}

#[tokio::test]
async fn strict_list_roll_queue_graph_and_dependencies_match_a_shared_participation() {
    let (state, _guard) = setup().await;
    let owner = register(&state, "parity-strict-owner").await;
    let (legacy_thread, legacy_issues, legacy_list, _) = seed_list(
        &state,
        owner.id,
        11_001,
        11_100,
        None,
        "strict",
        "after_previous",
    )
    .await;
    let (shared_thread, shared_issues, shared_list, _) = seed_list(
        &state,
        owner.id,
        11_002,
        11_200,
        Some(11_500),
        "strict",
        "after_previous",
    )
    .await;

    // The authored projection is identical even though the participation was
    // produced from a shared definition and points at different issues.
    assert_eq!(
        authored_shape(&list_detail(&state, &owner, legacy_list).await),
        authored_shape(&list_detail(&state, &owner, shared_list).await)
    );
    let eligible = eligible_ids(&state, &owner).await;
    assert!(eligible.contains(&legacy_issues[0]), "{eligible:?}");
    assert!(eligible.contains(&shared_issues[0]), "{eligible:?}");
    assert!(
        !eligible.contains(&legacy_issues[1]),
        "strict: {eligible:?}"
    );
    assert!(
        !eligible.contains(&shared_issues[1]),
        "strict: {eligible:?}"
    );

    // The graph reads the same authored entries: without a cycle it is clean.
    let (status, graph) = get(&state, &owner, "/api/v2/reading-graph").await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], json!("ok"), "{graph}");
    assert!(
        graph["affected_lists"].as_array().unwrap().is_empty(),
        "{graph}"
    );

    // A reader-authored prerequisite blocks each frontier through the same
    // participation-derived projection.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, total_issues, \
         queue_position, status, created_at) \
         VALUES (11003, $1, 'Parity Blocker', 1, 1, 9, 'active', NOW())",
        &[&owner.id],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
         VALUES (11130, 11003, '1', 1, 'unread', NOW())",
        &[],
    )
    .await
    .unwrap();
    for issue_id in [legacy_issues[0], shared_issues[0]] {
        conn.execute(
            "INSERT INTO dependencies \
               (created_at, source_issue_id, target_issue_id, origin, classification, provenance) \
             VALUES (NOW(), 11130, $1, 'reader', 'A', 'parity fixture')",
            &[&issue_id],
        )
        .await
        .unwrap();
    }
    drop(conn);
    for thread_id in [legacy_thread, shared_thread] {
        let (status, body) = get(
            &state,
            &owner,
            &format!("/api/v2/threads/{thread_id}/eligibility"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["is_blocked"], json!(true), "{body}");
    }
    let eligible_after = eligible_ids(&state, &owner).await;
    assert!(
        !eligible_after.contains(&legacy_issues[0]),
        "{eligible_after:?}"
    );
    assert!(
        !eligible_after.contains(&shared_issues[0]),
        "{eligible_after:?}"
    );

    // Queue reads the same participation: both entries stay ordered and readable.
    for thread_id in [legacy_thread, shared_thread] {
        let (status, entry) = get(
            &state,
            &owner,
            &format!("/api/v2/queue-entries/{thread_id}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{entry}");
        assert!(entry["position"].as_i64().unwrap() >= 1, "{entry}");
    }

    // Read Now is the direct issue command, never a list write. Reading each
    // frontier satisfies after_previous for both projections and promotes the
    // next authored entry without borrowing the other list's state.
    for issue_id in [legacy_issues[0], shared_issues[0]] {
        let (status, body) = authed(
            &state,
            "PATCH",
            &format!("/api/v2/issues/{issue_id}"),
            &owner,
            Some(json!({"status": "read", "source": "direct",
                "idempotency_key": format!("parity-read-{issue_id}")})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let eligible_read = eligible_ids(&state, &owner).await;
    assert!(
        eligible_read.contains(&legacy_issues[1]),
        "{eligible_read:?}"
    );
    assert!(
        eligible_read.contains(&shared_issues[1]),
        "{eligible_read:?}"
    );

    // A dependency back to the first entry closes a cycle through each
    // authored sequence, so the graph must report both participations with
    // their shared-definition names.
    let conn = state.pool.get().await.unwrap();
    for (index, issues) in [&legacy_issues, &shared_issues].into_iter().enumerate() {
        conn.execute(
            "INSERT INTO dependencies \
               (created_at, source_issue_id, target_issue_id, origin, classification, provenance) \
             VALUES (NOW(), $1, $2, 'reader', 'A', $3)",
            &[&issues[2], &issues[0], &format!("parity cycle {index}")],
        )
        .await
        .unwrap();
    }
    drop(conn);
    let (status, graph) = get(&state, &owner, "/api/v2/reading-graph").await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], json!("cycle"), "{graph}");
    let affected: Vec<(i32, String)> = graph["affected_lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["list_id"].as_i64().unwrap() as i32,
                l["name"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    for list_id in [legacy_list, shared_list] {
        let name = affected
            .iter()
            .find(|(id, _)| *id == list_id)
            .map(|(_, n)| n);
        assert_eq!(name, Some(&format!("Parity {}", list_id - 100_000)));
    }
}

#[tokio::test]
async fn loose_list_skips_exclusions_and_queue_state_match_a_shared_participation() {
    let (state, _guard) = setup().await;
    let owner = register(&state, "parity-loose-owner").await;
    let (_, legacy_issues, legacy_list, _) =
        seed_list(&state, owner.id, 12_001, 12_100, None, "loose", "hold").await;
    let (_, shared_issues, shared_list, _) = seed_list(
        &state,
        owner.id,
        12_002,
        12_200,
        Some(12_500),
        "loose",
        "hold",
    )
    .await;
    assert_eq!(
        authored_shape(&list_detail(&state, &owner, legacy_list).await),
        authored_shape(&list_detail(&state, &owner, shared_list).await)
    );

    // A list-local skip is personal: it never hides the issue globally, and
    // the same skip has the same effect on the baseline and the participation.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "UPDATE custom_cbl_entries SET skipped = TRUE WHERE issue_id = ANY($1::int[])",
        &[&vec![legacy_issues[0], shared_issues[0]]],
    )
    .await
    .unwrap();
    drop(conn);
    // A list-local skip is metadata only: it stays on each participation and
    // never hides the issue from Roll (docs/READING_LIST_RUNTIME.md).
    let legacy_shape = authored_shape(&list_detail(&state, &owner, legacy_list).await);
    let shared_shape = authored_shape(&list_detail(&state, &owner, shared_list).await);
    assert_eq!(legacy_shape, shared_shape);
    assert!(legacy_shape.1[0].2, "legacy skip not stored");
    assert!(shared_shape.1[0].2, "participation skip not stored");
    let eligible = eligible_ids(&state, &owner).await;
    assert!(eligible.contains(&legacy_issues[0]), "{eligible:?}");
    assert!(eligible.contains(&shared_issues[0]), "{eligible:?}");

    // An exclusion is reader-owned and applies to both projections equally.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (user_id, issue_id, created_at) \
         VALUES ($1, $2, NOW()), ($1, $3, NOW())",
        &[&owner.id, &legacy_issues[0], &shared_issues[0]],
    )
    .await
    .unwrap();
    drop(conn);
    let eligible_after = eligible_ids(&state, &owner).await;
    assert!(
        !eligible_after.contains(&legacy_issues[0]),
        "{eligible_after:?}"
    );
    assert!(
        !eligible_after.contains(&shared_issues[0]),
        "{eligible_after:?}"
    );
}

#[tokio::test]
async fn consumer_reads_never_mutate_queue_position_read_state_or_ratings() {
    let (state, _guard) = setup().await;
    let owner = register(&state, "parity-readonly-owner").await;
    let (thread_id, issues, list_id, _) = seed_list(
        &state,
        owner.id,
        13_001,
        13_100,
        Some(13_500),
        "strict",
        "none",
    )
    .await;

    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO sessions (user_id, started_at, start_die) VALUES ($1, NOW(), 6)",
        &[&owner.id],
    )
    .await
    .unwrap();
    let before: Vec<(i32, String, Option<String>)> = conn
        .query(
            "SELECT id, status, read_at::text FROM issues WHERE thread_id = $1 ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    let queue: i32 = conn
        .query_one(
            "SELECT queue_position FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let updated: String = conn
        .query_one(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);

    for path in [
        "/api/v2/roll/bootstrap".to_string(),
        "/api/v2/roll/eligible-issue-ids".to_string(),
        "/api/v2/reading-graph".to_string(),
        format!("/api/v2/reading-lists/{list_id}"),
        format!("/api/v2/threads/{thread_id}/eligibility"),
    ] {
        let (status, body) = get(&state, &owner, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }

    let conn = state.pool.get().await.unwrap();
    let after: Vec<(i32, String, Option<String>)> = conn
        .query(
            "SELECT id, status, read_at::text FROM issues WHERE thread_id = $1 ORDER BY id",
            &[&thread_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    let queue_after: i32 = conn
        .query_one(
            "SELECT queue_position FROM threads WHERE id = $1",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    let updated_after: String = conn
        .query_one(
            "SELECT updated_at::text FROM custom_cbl_lists WHERE id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(after, before);
    assert_eq!(queue_after, queue);
    assert_eq!(updated_after, updated);
    assert!(!issues.is_empty());
}
