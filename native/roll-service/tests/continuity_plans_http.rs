#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression for #6508: saving or deleting a legacy continuity plan must never
//! create, upsert or retire canonical `dependencies` edges, while a
//! reader-authored prerequisite created through the canonical dependencies API
//! keeps blocking Roll eligibility exactly as before.
//!
//! The pre-#6508 writer compiled a plan's checkpoint intent into
//! `canonical:rule:` dependency rows and retired them on delete, so deleting a
//! plan could unblock an issue a reader still depends on. Plan writes now own
//! only their `continuity_rules` rows and `reading_plan_issues` membership.
//!
//! Every assertion runs against the disposable canonical database and fails
//! loudly when `RUST_ROLL_TEST_DATABASE_URL` is absent; there is no skip path
//! (CI provides the DSN).

mod reading_plan_test_support;

use axum::http::StatusCode;
use comicpile_roll_service::{test_support, AppState};
use reading_plan_test_support::{dependency_rows, register, seed_thread, send};
use serde_json::{json, Value};
use std::sync::Arc;

/// Canonical disposable database state; panics when the test DSN is missing.
async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(4)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

/// Ordered eligible issue ids for the reader's current die.
async fn eligible_ids(state: &Arc<AppState>, auth: (&str, &str)) -> Vec<i32> {
    let (status, body) = send(state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["issue_ids"]
        .as_array()
        .expect("eligible issue_ids array")
        .iter()
        .map(|value| value.as_i64().expect("eligible issue id") as i32)
        .collect()
}

/// A legacy plan whose checkpoint node links `checkpoint` back to `host`.
fn plan(name: &str, host: i32, checkpoint: i32) -> Value {
    json!({
        "name": name,
        "ordering_mode": "informational",
        "lanes": [{"id": "main", "name": "Main", "order": 0}],
        "nodes": [
            {"id": "n0", "node_type": "issue", "ref_id": host, "lane_id": "main", "position": 0},
            {
                "id": "n1",
                "node_type": "issue",
                "ref_id": checkpoint,
                "lane_id": "main",
                "position": 1,
                "is_checkpoint": true,
                "checkpoint_target_ref_id": host
            }
        ]
    })
}

#[tokio::test]
async fn plan_save_edit_and_delete_leave_dependencies_unchanged() {
    let (state, _db) = database().await;
    let (token, csrf, user_id) = register(&state, "cp-6508").await;
    let auth = (token.as_str(), csrf.as_str());

    // Four single-issue threads: a reader prerequisite pair plus the two plan
    // nodes whose checkpoint the pre-#6508 writer compiled into a canonical
    // dependency edge.
    let (_, source) = seed_thread(&state, user_id, "T1", 1, &["1"]).await;
    let (_, target) = seed_thread(&state, user_id, "T2", 2, &["1"]).await;
    let (_, plan) = seed_thread(&state, user_id, "T3", 3, &["1", "2"]).await;
    let (_, other) = seed_thread(&state, user_id, "T4", 4, &["1"]).await;
    let (source, target, host, checkpoint) = (
        source["1"],
        target["1"],
        plan["1"],
        plan["2"],
    );

    // Without a reader prerequisite every frontier is eligible.
    let eligible = eligible_ids(&state, auth).await;
    assert!(
        eligible.contains(&target),
        "the dependency target starts eligible: {eligible:?}"
    );

    // A reader-authored prerequisite through the canonical API must keep
    // blocking its target exactly as before this change.
    let (status, created_dep) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": source,
            "target_type": "issue",
            "target_id": target
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_dep}");
    let eligible = eligible_ids(&state, auth).await;
    assert!(
        eligible.contains(&source),
        "the prerequisite source stays eligible: {eligible:?}"
    );
    assert!(
        !eligible.contains(&target),
        "the reader prerequisite must block its target: {eligible:?}"
    );

    // Snapshot every dependency row so an insert, upsert or retire cannot hide.
    let before = dependency_rows(&state).await;
    assert_eq!(before.len(), 1, "only the reader prerequisite exists");
    drop(other);

    // Save: the checkpoint node compiles a rule, never a dependency edge.
    let (status, created) = send(
        &state,
        auth,
        "POST",
        "/api/v2/continuity-plans/",
        Some(plan("P", host, checkpoint)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let plan_id = created["id"].as_i64().expect("plan id");

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan create must not insert or upsert a canonical dependency edge"
    );
    let eligible = eligible_ids(&state, auth).await;
    assert!(
        !eligible.contains(&target),
        "plan create must not unblock the reader prerequisite target: {eligible:?}"
    );

    // Edit: neither the retired pair nor the newly intended one is written.
    let mut edit = plan("P2", host, checkpoint);
    edit["expected_updated_at"] = created["updated_at"].clone();
    let (status, updated) = send(
        &state,
        auth,
        "PUT",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        Some(edit),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan edit must not insert, upsert or retire a canonical dependency edge"
    );
    let eligible = eligible_ids(&state, auth).await;
    assert!(
        !eligible.contains(&target),
        "plan edit must not unblock the reader prerequisite target: {eligible:?}"
    );

    // Delete: the plan's rules vanish, its edges are left for their owners.
    let (status, _) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/continuity-plans/{plan_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    assert_eq!(
        dependency_rows(&state).await,
        before,
        "plan delete must not retire dependency edges"
    );
    let eligible = eligible_ids(&state, auth).await;
    assert!(
        !eligible.contains(&target),
        "plan delete must not unblock the reader prerequisite target: {eligible:?}"
    );
}