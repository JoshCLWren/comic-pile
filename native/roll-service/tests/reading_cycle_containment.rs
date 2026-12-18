#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Production-shaped regressions for the reading-dependency cycle outage (#4684).
//!
//! Canonical Alembic schema only: `test_support` loads the real `pg_dump`
//! fixture and connects with the DML-only role. The historical incident
//! identities come from `incident_fixtures`, but every row is allocated through
//! `INSERT ... RETURNING` on the disposable database.
//!
//! These tests exercise the real mounted Rust `/api/v2` handlers and the one
//! production Reading List validator. They do not build a parallel graph engine or
//! mock validation.

mod incident_fixtures;
#[allow(dead_code)]
mod reading_plan_test_support;
use incident_fixtures as fixture;

use axum::http::StatusCode;
use comicpile_roll_service::{config::Config, test_support, AppState};
use reading_plan_test_support::{
    bprd_list_order, cycle_edges, mark_read_and_rate, position_order, register, seed_list,
    seed_plan, seed_thread, send,
};
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("4".into()),
            // Fixture-only budget (cf. #7068): register runs a debug-build
            // bcrypt hash inside the request budget, which can exceed the
            // production timeouts under CI parallel load.
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
            "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn database() -> Option<(Arc<AppState>, tokio::sync::MutexGuard<'static, ()>)> {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    Some((state, guard))
}

// Explicit contradictions are fixture data, not inferred series order.
async fn seed_reader_prerequisites(state: &Arc<AppState>, pairs: &[(i32, i32)]) {
    let conn = state.pool.get().await.unwrap();
    let (sources, targets): (Vec<i32>, Vec<i32>) = pairs.iter().copied().unzip();
    conn.execute(
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, origin) \
         SELECT NOW(), src, dst, 'reader' FROM unnest($1::int[], $2::int[]) AS p(src, dst)",
        &[&sources, &targets],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn confirmed_repair_revalidates_after_waiting_for_a_graph_writer() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "repair-race").await;
    let (_, issues) = seed_thread(&state, owner, "Race Series", 1, &["1", "2", "3"]).await;
    // A strict backwards edge (3 -> 1) conflicts with an explicit prerequisite.
    seed_reader_prerequisites(&state, &[(issues["1"], issues["3"])]).await;
    let list = seed_list(
        &state,
        owner,
        "Race List",
        "strict",
        &[issues["3"], issues["1"]],
    )
    .await;
    let request = json!({
        "action": "delete_list_entry",
        "list_id": list,
        "issue_id": issues["1"],
    });
    let (preview_status, preview) = send(
        &state,
        (&token, &csrf),
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(request.clone()),
    )
    .await;
    assert_eq!(preview_status, StatusCode::OK, "{preview}");
    assert_eq!(preview["status_before"], "cycle");
    // A successful preview proves the requested action was offered, and
    // its projected graph is the *post-repair* graph, not the original one.
    assert_eq!(preview["status_after"], "ok");

    // Simulate a competing, correctly serialized Reading List writer holding
    // the exact same advisory lock as dependency creation and repair.
    let mut writer = state.pool.get().await.unwrap();
    let writer_tx = writer.transaction().await.unwrap();
    writer_tx
        .execute(
            "SELECT pg_advisory_xact_lock($1,$2)",
            &[&699001_i32, &owner],
        )
        .await
        .unwrap();

    let request = json!({
        "action": "delete_list_entry",
        "list_id": list,
        "issue_id": issues["1"],
        "confirm": true,
    });
    let repair_state = state.clone();
    let task = tokio::spawn(async move {
        send(
            &repair_state,
            (&token, &csrf),
            "POST",
            "/api/v2/reading-graph/repairs",
            Some(request),
        )
        .await
    });

    // Wait for the handler to attempt its reader lock. On the previous
    // implementation its snapshot was already read at this point, so the
    // following graph edit caused an unsafe stale repair. This is a real
    // PostgreSQL lock wait rather than a timing-dependent sleep.
    let observer = state.pool.get().await.unwrap();
    let observer_ref = &observer;
    test_support::wait_for_condition(
        "confirmed repair should block on the writer's advisory lock",
        || {
            Box::pin(async move {
                observer_ref
                    .query_one(
                        "SELECT EXISTS(SELECT 1 FROM pg_locks
                     WHERE locktype='advisory' AND NOT granted
                       AND classid::integer=$1 AND objid::integer=$2)",
                        &[&699001_i32, &owner],
                    )
                    .await
                    .unwrap()
                    .get::<_, bool>(0)
            })
        },
    )
    .await;

    // The writer resolves the cycle by deleting a *different* list entry.
    // The requested entry still exists, but is no longer an offered repair.
    writer_tx
        .execute(
            "DELETE FROM custom_cbl_entries WHERE list_id=$1 AND issue_id=$2",
            &[&list, &issues["3"]],
        )
        .await
        .unwrap();
    writer_tx.commit().await.unwrap();
    drop(writer);
    drop(observer);

    let (status, response) = task.await.unwrap();
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response}");
    assert_eq!(
        response["detail"],
        "Repair is not applicable to the current reading graph"
    );

    let reader = state.pool.get().await.unwrap();
    let remaining: Vec<i32> = reader
        .query(
            "SELECT issue_id FROM custom_cbl_entries WHERE list_id=$1 ORDER BY position",
            &[&list],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        remaining,
        vec![issues["1"]],
        "stale repair must not delete it"
    );
}

#[tokio::test]
async fn create_issue_beyond_maximum_anchors_before_trailing_special() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "natural-maximum").await;
    let labels = ["1", "2", "5", "7", "8", "Annual 1", "9", "10", "Special 0"];
    let (thread, _issue_ids) = seed_thread(&state, owner, "Natural Maximum", 1, &labels).await;
    let before = position_order(&state, thread).await;

    let (status, created) = send(
        &state,
        (&token, &csrf),
        "POST",
        &format!("/api/v2/threads/{thread}/issues"),
        Some(json!({"issue_range": "11"})),
    )
    .await;

    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["issues"].as_array().unwrap().len(), 1);
    assert_eq!(created["issues"][0]["issue_number"], "11");
    let after = position_order(&state, thread).await;
    assert_eq!(
        after
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>(),
        vec![
            "1",
            "2",
            "5",
            "7",
            "8",
            "Annual 1",
            "9",
            "10",
            "11",
            "Special 0",
        ]
    );
    let existing_after: Vec<(String, i32)> = after
        .into_iter()
        .filter(|(label, _)| label != "11")
        .collect();
    assert_eq!(
        existing_after, before,
        "existing issue order and identities must be preserved"
    );
}

#[tokio::test]
async fn bprd_normal_add_preserves_reader_order_and_return_master_history() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "bprd-normal").await;
    let auth = (token.as_str(), csrf.as_str());

    let labels: Vec<&str> = fixture::BPRD_BEFORE_ISSUE_NUMBERS
        .iter()
        .map(|number| Box::leak(number.to_string().into_boxed_str()) as &str)
        .collect();
    let (bprd, bprd_ids) = seed_thread(&state, owner, "B.P.R.D.: Hell on Earth", 1, &labels).await;
    let julix = seed_list(
        &state,
        owner,
        "Mignolaverse — Julix Comics (Unread)",
        "strict",
        &bprd_list_order(&bprd_ids),
    )
    .await;
    // A separate story-arc thread holds the original physical #98–#102 identities.
    let (return_master, master_ids) = seed_thread(
        &state,
        owner,
        "B.P.R.D.: The Return of the Master",
        2,
        &["1", "2", "3", "4", "5"],
    )
    .await;
    let mut protected_events = vec![];
    for label in ["3", "4", "5"] {
        protected_events.push(
            mark_read_and_rate(
                &state,
                owner,
                master_ids[label],
                (label != "3").then_some(fixture::RETURN_MASTER_LATER_RATING as f64),
            )
            .await,
        );
    }
    // A genuinely unrelated healthy series must keep rolling.
    let (_healthy, healthy_ids) = seed_thread(
        &state,
        owner,
        fixture::UNRELATED_FIXTURE_THREAD,
        3,
        &[fixture::UNRELATED_FIXTURE_ISSUE_NO],
    )
    .await;

    let before = position_order(&state, bprd).await;
    let (status, created) = send(
        &state,
        auth,
        "POST",
        &format!("/api/v2/threads/{bprd}/issues"),
        Some(json!({"issue_range": fixture::BPRD_INSERTED_NUMBERS
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(",")})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["issues"].as_array().unwrap().len(), 2);

    // Existing relative order is unchanged; new labels append because the
    // reader-authored series order is intentionally non-monotonic.
    let after = position_order(&state, bprd).await;
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(
        after[before.len()..]
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>(),
        vec!["101", "102"]
    );

    // No global cycle was introduced.
    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(graph["status"], "ok");

    // The healthy series still rolls, and the added labels are not silent
    // duplicates of the completed Return of the Master chapters.
    let (status, eligible) =
        send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(status, StatusCode::OK, "{eligible}");
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert!(eligible_ids.contains(&healthy_ids["1"]));
    assert!(eligible_ids.contains(&bprd_ids["129"]));
    for issue in created["issues"].as_array().unwrap() {
        let id = issue["id"].as_i64().unwrap() as i32;
        assert!(!eligible_ids.contains(&id));
    }

    // Original reads and ratings remain exactly as they were.
    let conn = state.pool.get().await.unwrap();
    let master_rows = conn
        .query(
            "SELECT id, status FROM issues WHERE thread_id=$1 ORDER BY position",
            &[&return_master],
        )
        .await
        .unwrap();
    assert_eq!(
        master_rows.len(),
        5,
        "no issue was auto-created in the arc thread"
    );
    for row in &master_rows {
        let id: i32 = row.get(0);
        if ["3", "4", "5"].iter().any(|label| master_ids[*label] == id) {
            assert_eq!(row.get::<_, String>(1), "read");
        }
    }
    for event_id in protected_events {
        let exists: bool = conn
            .query_one(
                "SELECT EXISTS(SELECT 1 FROM events WHERE id=$1)",
                &[&event_id],
            )
            .await
            .unwrap()
            .get(0);
        assert!(exists, "historical rating event {event_id} was not removed");
    }
    let rated: Vec<(i32, f64)> = conn
        .query(
            "SELECT issue_id, rating FROM events
             WHERE issue_id=ANY($1) ORDER BY issue_id",
            &[&vec![master_ids["4"], master_ids["5"]]],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        rated,
        vec![
            (master_ids["4"], fixture::RETURN_MASTER_LATER_RATING as f64),
            (master_ids["5"], fixture::RETURN_MASTER_LATER_RATING as f64),
        ]
    );
    // The source list is unchanged and still references the original PK.
    let list_entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id=$1",
            &[&julix],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(list_entries as usize, bprd_list_order(&bprd_ids).len());
}

#[tokio::test]
async fn bprd_explicit_cycle_preserves_historical_repair_and_read_coverage() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "bprd-legacy").await;
    let auth = (token.as_str(), csrf.as_str());

    // The former all-numeric insertion produced this persisted order.
    let broken_labels: Vec<&str> = fixture::BPRD_BROKEN_NUMERIC_ORDER
        .iter()
        .map(|number| Box::leak(number.to_string().into_boxed_str()) as &str)
        .collect();
    let (bprd, ids) =
        seed_thread(&state, owner, "B.P.R.D.: Hell on Earth", 1, &broken_labels).await;
    let julix = seed_list(
        &state,
        owner,
        "Mignolaverse — Julix Comics (Unread)",
        "strict",
        &bprd_list_order(&ids),
    )
    .await;
    let (_healthy, healthy_ids) = seed_thread(
        &state,
        owner,
        fixture::UNRELATED_FIXTURE_THREAD,
        2,
        &[fixture::UNRELATED_FIXTURE_ISSUE_NO],
    )
    .await;

    // Preserve the historical witness as explicit reader constraints for
    // this containment/repair regression. Numeric order alone is now fallback.
    let forward: Vec<_> = fixture::BPRD_CYCLE_PATH
        .iter()
        .skip(1)
        .map(|number| ids[&number.to_string()])
        .collect();
    let reader_edges: Vec<_> = forward.windows(2).map(|pair| (pair[0], pair[1])).collect();
    seed_reader_prerequisites(&state, &reader_edges).await;
    // Strict authoring preflight still rejects the true authored cycle atomically.
    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        &format!("/api/v2/threads/{bprd}/issues"),
        Some(json!({"issue_range": "103"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let detail = rejected["detail"].as_str().unwrap();
    assert!(detail.contains("Reading constraint cycle"), "{detail}");
    assert!(detail.contains("142"), "{detail}");
    assert!(detail.contains("130"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");
    assert!(!position_order(&state, bprd)
        .await
        .iter()
        .any(|(label, _)| label == "103"));

    // Read-side containment: the same persisted graph no longer 500s.
    for path in [
        "/api/v2/roll/eligible-issue-ids",
        "/api/v2/roll/die-state",
        "/api/v2/threads",
        "/api/v2/reading-graph",
    ] {
        let (status, body) = send(&state, auth, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }
    let (_, eligible) = send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(
        eligible["graph_status"], "cycle",
        "a real cycle stays visible even while an unaffected series is eligible"
    );
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(eligible_ids, vec![healthy_ids["1"]]);

    let (_, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(graph["status"], "cycle");
    assert!(graph["affected_lists"]
        .as_array()
        .unwrap()
        .iter()
        .any(|list| list["name"] == "Mignolaverse — Julix Comics (Unread)"));
    let edges = cycle_edges(&graph);
    assert!(edges.contains(&(
        "B.P.R.D.: Hell on Earth".into(),
        "142".into(),
        "B.P.R.D.: Hell on Earth".into(),
        "130".into(),
        "strict_order".into(),
    )));
    assert!(edges
        .iter()
        .any(|(source_series, source, target_series, target, kind)| {
            source_series == "B.P.R.D.: Hell on Earth"
                && source == "139"
                && target_series == "B.P.R.D.: Hell on Earth"
                && target == "140"
                && kind == "series_order"
        }));

    // Manual Read/Rate remains available on the affected series.
    let read_target = ids["131"];
    let (status, rated) = send(
        &state,
        auth,
        "PATCH",
        &format!("/api/v2/issues/{read_target}"),
        Some(json!({"status": "read", "rating": 4.0, "idempotency_key": "incident-4684-read"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rated}");

    // Repair deletes only the list constraint and restores the affected series.
    let (status, repaired) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list", "list_id": julix, "confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repaired}");
    assert_eq!(repaired["status_after"], "ok");
    let (_, healthy_graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(healthy_graph["status"], "ok");
    let (_, eligible) = send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(eligible["graph_status"], "ok");
    let ids_after: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert!(!ids_after.is_empty());
    assert!(ids_after.contains(&healthy_ids["1"]));
    // The repaired graph is readable and rollable again. Canonical physical
    // identity for duplicate #101/#102 remains tracked by #4667/#4653; this
    // incident fix does not silently mark or delete those historical rows.
}

#[tokio::test]
async fn retired_issue_delete_changes_nothing_and_readding_label_does_not_heal() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "qa-morning").await;
    let auth = (token.as_str(), csrf.as_str());
    let (superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2", "3"]).await;
    let (_batman, ba) = seed_thread(&state, owner, "Batman", 2, &["1", "2"]).await;
    let list = seed_list(
        &state,
        owner,
        "QA Destructive A",
        "strict",
        &[su["1"], su["2"], su["3"], ba["1"], ba["2"]],
    )
    .await;
    let plan = seed_plan(&state, owner, "QA Destructive A", list).await;
    let original_two = su["2"];
    let history = mark_read_and_rate(&state, owner, su["1"], Some(4.5)).await;

    // #6742: destructive issue delete is retired. The route is not
    // registered, so the router answers 405 before any writer runs.
    let (status, rejected) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/issues/{original_two}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{rejected}");

    // Nothing was mutated: issue, list entry, plan source and history survive.
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one("SELECT count(*) FROM issues WHERE id=$1", &[&original_two])
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
    let entries: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id=$1 AND issue_id=$2",
            &[&list, &original_two],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(entries, 1);
    let plan_sources: i64 = conn
        .query_one(
            "SELECT count(*) FROM reading_plan_sources WHERE plan_id=$1 AND custom_cbl_list_id=$2",
            &[&plan, &list],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(plan_sources, 1);
    let history_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id=$1)",
            &[&history],
        )
        .await
        .unwrap()
        .get(0);
    assert!(history_exists);

    // Re-adding the same label creates a different PK; the list still points at
    // the original, so the string label alone does not heal anything.
    let (status, created) = send(
        &state,
        auth,
        "POST",
        &format!("/api/v2/threads/{superman}/issues"),
        Some(json!({"issue_range": "2"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{created}");
    assert!(created["detail"]
        .as_str()
        .unwrap()
        .contains("already exist"));
    let (status, created_other) = send(
        &state,
        auth,
        "POST",
        &format!("/api/v2/threads/{superman}/issues"),
        Some(json!({"issue_range": "4"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created_other}");
    let new_four = created_other["issues"][0]["id"].as_i64().unwrap() as i32;
    let still_original: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id=$1 AND issue_id=$2",
            &[&list, &original_two],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(still_original, 1);
    let new_four_in_list: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_entries WHERE list_id=$1 AND issue_id=$2",
            &[&list, &new_four],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(new_four_in_list, 0);
}

#[tokio::test]
async fn evening_four_edge_cycle_is_repairable_and_two_owners_stay_isolated() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "muse-evening").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, other) = register(&state, "muse-second-owner").await;
    let other_auth = (other_token.as_str(), other_csrf.as_str());

    // Exact QA evening identities, allocated fresh.
    let (superman, su) = seed_thread(&state, owner, "Superman", 1, &["1", "2", "3"]).await;
    let (_batman, ba) = seed_thread(&state, owner, "Batman", 2, &["1", "2"]).await;
    let list_a = seed_list(
        &state,
        owner,
        "QA Destructive C",
        "strict",
        &[su["1"], su["2"], su["3"], ba["1"], ba["2"]],
    )
    .await;
    let list_b = seed_list(
        &state,
        owner,
        "QA Destructive B - Tab2",
        "strict",
        &[su["1"], ba["1"], ba["2"], su["2"]],
    )
    .await;
    let (_unrelated, unrelated_ids) = seed_thread(
        &state,
        owner,
        fixture::UNRELATED_FIXTURE_THREAD,
        3,
        &[fixture::UNRELATED_FIXTURE_ISSUE_NO],
    )
    .await;
    let (_other_unrelated, other_ids) =
        seed_thread(&state, other, "Other owner healthy series", 1, &["1"]).await;
    let plan_new = seed_plan(&state, owner, "QA Destructive C plan", list_a).await;
    let plan_prior = seed_plan(&state, owner, "QA Destructive A plan", list_b).await;
    let plan_linked = seed_plan(&state, owner, "QA Destructive C linked view", list_a).await;
    let history = mark_read_and_rate(&state, owner, su["1"], Some(4.0)).await;

    // The exact four-edge cycle exists in the stored graph.
    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "cycle");
    let edges = cycle_edges(&graph);
    let expected: BTreeSet<(String, String, String, String, String)> = [
        ("Superman", "3", "Batman", "1", "strict_order"),
        ("Batman", "1", "Batman", "2", "series_order"),
        ("Batman", "2", "Superman", "2", "strict_order"),
        ("Superman", "2", "Superman", "3", "series_order"),
    ]
    .into_iter()
    .map(|(a, b, c, d, kind)| {
        (
            a.to_string(),
            b.to_string(),
            c.to_string(),
            d.to_string(),
            kind.to_string(),
        )
    })
    .collect();
    assert!(expected.is_subset(&edges), "{edges:?}");
    assert_eq!(graph["affected_lists"].as_array().unwrap().len(), 2);

    // A projected edit that would preserve the cycle is rejected before write.
    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        &format!("/api/v2/threads/{superman}/issues"),
        Some(json!({"issue_range": "4"})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    assert!(rejected["detail"]
        .as_str()
        .unwrap()
        .contains("Nothing was changed"));

    // Read paths stay available for the affected owner and the second owner.
    for auth in [auth, other_auth] {
        for path in [
            "/api/v2/roll/eligible-issue-ids",
            "/api/v2/roll/die-state",
            "/api/v2/threads",
            "/api/v2/reading-graph",
        ] {
            let (status, body) = send(&state, auth, "GET", path, None).await;
            assert_eq!(status, StatusCode::OK, "{path}: {body}");
        }
    }
    let (_, eligible) = send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert_eq!(eligible_ids, vec![unrelated_ids["1"]]);
    let (_, other_eligible) = send(
        &state,
        other_auth,
        "GET",
        "/api/v2/roll/eligible-issue-ids",
        None,
    )
    .await;
    assert_eq!(
        other_eligible["issue_ids"].as_array().unwrap()[0]
            .as_i64()
            .unwrap() as i32,
        other_ids["1"]
    );

    // Owner isolation: another reader cannot repair this owner's list.
    let (status, cross_owner) = send(
        &state,
        other_auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list", "list_id": list_a, "confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{cross_owner}");

    // Deleting the observed plan does not delete list provenance.
    let conn = state.pool.get().await.unwrap();
    conn.execute("DELETE FROM continuity_plans WHERE id=$1", &[&plan_new])
        .await
        .unwrap();
    let list_still_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM custom_cbl_lists WHERE id=$1)",
            &[&list_a],
        )
        .await
        .unwrap()
        .get(0);
    assert!(list_still_exists);
    let prior_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM continuity_plans WHERE id=$1)",
            &[&plan_prior],
        )
        .await
        .unwrap()
        .get(0);
    assert!(prior_exists);

    // Repair the specific constraint first. The
    // Batman #2 -> Superman #2 edge belongs to this entry of list B.
    let (status, preview) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list_entry", "list_id": list_b, "issue_id": su["2"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["status_after"], "ok");

    let (status, applied) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list_entry", "list_id": list_b, "issue_id": su["2"], "confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert_eq!(applied["status_after"], "ok");

    // The retired Plan relationship is storage-only history (#3678): the
    // canonical list can now be deleted even though a Plan's source bridge
    // points at it. The bridge detaches in the same transaction
    // (ON DELETE SET NULL); the plan row remains as history.
    let (status, _) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/reading-lists/{list_a}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // All original Plan source identities remain intact.
    let prior_source: Option<i32> = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=$1",
            &[&plan_prior],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(prior_source, Some(list_b));
    // Deleting list A detached its retired Plan bridge in the same
    // transaction; the plan row and its source identity remain as history.
    let linked_source: Option<i32> = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=$1",
            &[&plan_linked],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(linked_source, None);
    let linked_plan_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM continuity_plans WHERE id=$1)",
            &[&plan_linked],
        )
        .await
        .unwrap()
        .get(0);
    assert!(linked_plan_exists);

    let (_, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(graph["status"], "ok");
    let (_, eligible) = send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert!(eligible_ids.contains(&unrelated_ids["1"]));
    // After the repairs the cycle is gone: Batman #1's only predecessor
    // (Superman #1, read) no longer gates it, so it is Roll-eligible again.
    assert!(eligible_ids.contains(&ba["1"]));

    // Legitimate history is intact after recovery.
    let history_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id=$1)",
            &[&history],
        )
        .await
        .unwrap()
        .get(0);
    assert!(history_exists);
    let still_read: String = conn
        .query_one("SELECT status FROM issues WHERE id=$1", &[&su["1"]])
        .await
        .unwrap()
        .get(0);
    assert_eq!(still_read, "read");
}

#[tokio::test]
async fn reading_list_resources_contain_cycles_and_reject_cyclic_creation() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "reading-list-owner").await;
    let auth = (token.as_str(), csrf.as_str());
    let (_other_token, _other_csrf, _other) = register(&state, "reading-list-other").await;

    let broken_labels: Vec<&str> = fixture::BPRD_BROKEN_NUMERIC_ORDER
        .iter()
        .map(|number| Box::leak(number.to_string().into_boxed_str()) as &str)
        .collect();
    let (_bprd, ids) =
        seed_thread(&state, owner, "B.P.R.D.: Hell on Earth", 1, &broken_labels).await;
    let list = seed_list(
        &state,
        owner,
        "Mignolaverse — Julix Comics (Unread)",
        "strict",
        &bprd_list_order(&ids),
    )
    .await;

    seed_reader_prerequisites(&state, &[(ids["130"], ids["142"])]).await;

    let (status, lists) = send(&state, auth, "GET", "/api/v2/reading-lists", None).await;
    assert_eq!(status, StatusCode::OK, "{lists}");
    assert!(lists
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == list));

    let (status, detail) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/reading-lists/{list}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["mode"], "strict");
    assert_eq!(detail["entries"].as_array().unwrap().len(), 2);

    let (status, reader) = send(
        &state,
        auth,
        "GET",
        &format!("/api/v2/reading-lists/{list}/reader"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{reader}");
    assert!(reader["entries"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["availability"] != "legacy"));

    // Creating another projection that closes the same cycle is rejected and
    // leaves the existing list count unchanged.
    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-lists",
        Some(json!({
            "name": "Rejected cycle list",
            "mode": "strict",
            "issue_ids": [ids["142"], ids["130"]]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rejected}");
    assert_eq!(
        rejected["detail"]["code"], "reading_list_cycle",
        "{rejected}"
    );
    assert!(
        !rejected["detail"]["path"].as_array().unwrap().is_empty(),
        "{rejected}"
    );
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE user_id=$1",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);
}

#[tokio::test]
async fn converted_legacy_cycle_does_not_block_creation_but_reader_cycle_does() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "converted-cycle-owner").await;
    let auth = (token.as_str(), csrf.as_str());
    let (_series, ids) = seed_thread(&state, owner, "X-Force", 1, &["1", "2", "3"]).await;
    let conn = state.pool.get().await.unwrap();

    // A historical converted back-edge closes the natural series order. It is
    // audit data: the row stays, but it has no Reading List execution authority.
    let converted_id: i32 = conn
        .query_one(
            "INSERT INTO dependencies
               (source_issue_id, target_issue_id, origin, classification, provenance, note, created_at)
             VALUES ($1,$2,'converted','B','historical classification unknown',
                     'cbl-order:legacy',NOW())
             RETURNING id",
            &[&ids["2"], &ids["1"]],
        )
        .await
        .unwrap()
        .get(0);

    let (status, created) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-lists",
        Some(json!({
            "name": "Allowed despite converted legacy cycle",
            "issue_ids": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["name"], "Allowed despite converted legacy cycle");

    let historical = conn
        .query_one(
            "SELECT origin, provenance FROM dependencies WHERE id=$1",
            &[&converted_id],
        )
        .await
        .unwrap();
    let origin: String = historical.get(0);
    let provenance: String = historical.get(1);
    assert_eq!(origin, "converted");
    assert_eq!(provenance, "historical classification unknown");

    // The same shape becomes authoritative only when explicitly reader-authored.
    conn.execute(
        "INSERT INTO dependencies
           (source_issue_id, target_issue_id, origin, classification, provenance, created_at)
         VALUES ($1,$2,'reader','A','Reader-authored through Dependency Builder',NOW())",
        &[&ids["3"], &ids["1"]],
    )
    .await
    .unwrap();

    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-lists",
        Some(json!({
            "name": "Rejected reader cycle",
            "issue_ids": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rejected}");
    assert_eq!(rejected["detail"]["code"], "reading_list_cycle");
    assert!(
        rejected["detail"]["path"]
            .as_array()
            .unwrap()
            .iter()
            .any(|edge| {
                edge["target_issue_name"] == "X-Force #1" && edge["prerequisite_origin"] == "reader"
            }),
        "{rejected}"
    );

    let list_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE user_id=$1",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(list_count, 1);
    let dependency_count: i64 = conn
        .query_one("SELECT count(*) FROM dependencies", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(dependency_count, 2);
}

#[tokio::test]
async fn reading_list_create_rejects_predecessor_confirmation_like_python() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "reading-list-confirmation").await;
    let auth = (token.as_str(), csrf.as_str());
    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-lists",
        Some(json!({
            "name": "Confirmed create",
            "issue_ids": [],
            "confirmed_predecessor_changes": []
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{rejected}");
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE user_id=$1",
            &[&owner],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 0);
}

#[tokio::test]
async fn list_update_requires_exact_predecessor_review() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "relink-list-update").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, _) = register(&state, "relink-list-update-foreign").await;
    let other = (other_token.as_str(), other_csrf.as_str());

    let (_superman, su) = seed_thread(&state, owner, "Superman", 1, &["1"]).await;
    let (_batman, ba) = seed_thread(&state, owner, "Batman", 2, &["1"]).await;
    let list_id = seed_list(
        &state,
        owner,
        "Reading List under Plan A",
        "strict",
        &[su["1"], ba["1"]],
    )
    .await;
    let event_id = mark_read_and_rate(&state, owner, su["1"], Some(4.0)).await;
    let path = format!("/api/v2/reading-lists/{list_id}");
    let before = json!({
        "name": "Reading List under Plan A",
        "mode": "strict",
        "issue_ids": [ba["1"], su["1"]],
    });

    // A second owner cannot use the v2 editor to mutate this list.
    let (status, foreign) = send(&state, other, "PUT", &path, Some(before.clone())).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign}");
    let (status, needs_ack) = send(&state, auth, "PUT", &path, Some(before.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{needs_ack}");
    assert_eq!(
        needs_ack["detail"]["code"],
        "reading_list_predecessor_confirmation_required"
    );
    let confirmation = needs_ack["detail"]["predecessor_changes"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(confirmation.len(), 2);

    // A rejected attempt cannot reorder entries or change the saved source.
    let (status, unchanged) = send(&state, auth, "GET", &path, None).await;
    assert_eq!(status, StatusCode::OK, "{unchanged}");
    assert_eq!(unchanged["entries"][0]["issue_id"], su["1"]);

    let (status, edited) = send(
        &state,
        auth,
        "PUT",
        &path,
        Some(json!({
            "name": "Reading List under Plan A",
            "mode": "strict",
            "issue_ids": [ba["1"], su["1"]],
            "confirmed_predecessor_changes": confirmation
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["entries"][0]["issue_id"], ba["1"]);

    let conn = state.pool.get().await.unwrap();
    let history_preserved: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id=$1 AND issue_id=$2)",
            &[&event_id, &su["1"]],
        )
        .await
        .unwrap()
        .get(0);
    assert!(history_preserved);
}

#[tokio::test]
async fn dependency_create_rejects_combined_series_and_strict_list_cycle() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "dependency-cycle-owner").await;
    let auth = (token.as_str(), csrf.as_str());

    // Series order alone is acyclic: A1 -> A2 and B1 -> B2. The strict list
    // adds B1 -> A2. A reader prerequisite A2 -> B1 closes a loop that no
    // single constraint family contains; the Python dependency surface only
    // checked dependency edges, so this edge could previously be committed
    // and then outage every read path (#4684 Muse-shaped cycle).
    let (_a, a_ids) = seed_thread(&state, owner, "Alpha", 1, &["1", "2"]).await;
    let (_b, b_ids) = seed_thread(&state, owner, "Beta", 2, &["1", "2"]).await;
    seed_list(
        &state,
        owner,
        "Crossing strict list",
        "strict",
        &[b_ids["1"], a_ids["2"]],
    )
    .await;

    let (status, rejected) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["2"],
            "target_type": "issue",
            "target_id": b_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let detail = rejected["detail"].as_str().unwrap();
    assert!(detail.contains("Reading constraint cycle"), "{detail}");
    assert!(detail.contains("Nothing was changed"), "{detail}");
    assert!(detail.contains("Alpha #2"), "{detail}");
    assert!(detail.contains("Beta #1"), "{detail}");

    // Nothing was persisted and unaffected readers keep working.
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT count(*) FROM dependencies WHERE origin='reader'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 0);
    for path in ["/api/v2/threads", "/api/v2/reading-graph"] {
        let (status, body) = send(&state, auth, "GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }

    // A benign edge that keeps the projected graph acyclic still succeeds.
    let (status, created) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": b_ids["2"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["source_label"], "Alpha #1");
    assert_eq!(created["target_label"], "Beta #2");
    assert_eq!(created["is_issue_level"], true);
}

#[tokio::test]
async fn dependency_lifecycle_validation_and_owner_scoped_delete() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "dependency-lifecycle-owner").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, _other) = register(&state, "dependency-lifecycle-other").await;
    let other_auth = (other_token.as_str(), other_csrf.as_str());

    let (_a, a_ids) = seed_thread(&state, owner, "Alpha", 1, &["1", "2"]).await;
    let (_b, b_ids) = seed_thread(&state, owner, "Beta", 2, &["1", "2"]).await;

    // Thread-level and mixed requests keep the Python rejection semantics.
    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "thread",
            "source_id": 1,
            "target_type": "thread",
            "target_id": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body["detail"]
        .as_str()
        .unwrap()
        .contains("no longer supported"));

    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": a_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, created) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": b_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let dependency_id = created["id"].as_i64().unwrap() as i32;

    // Duplicate edges are refused without a second row.
    let (status, body) = send(
        &state,
        auth,
        "POST",
        "/api/v2/dependencies/",
        Some(json!({
            "source_type": "issue",
            "source_id": a_ids["1"],
            "target_type": "issue",
            "target_id": b_ids["1"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["detail"], "Dependency already exists");

    // Another owner's delete sees the same 404 as a missing edge.
    let (status, body) = send(
        &state,
        other_auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");

    let (status, body) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["message"], "Dependency deleted");

    let (status, body) = send(
        &state,
        auth,
        "DELETE",
        &format!("/api/v2/dependencies/{dependency_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn reading_graph_repair_confirm_is_idempotent_after_success() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "repair-idempotent").await;
    let auth = (token.as_str(), csrf.as_str());
    let (other_token, other_csrf, _other) = register(&state, "repair-idempotent-other").await;
    let other_auth = (other_token.as_str(), other_csrf.as_str());

    let (_thread, ids) =
        seed_thread(&state, owner, "B.P.R.D.: Hell on Earth", 1, &["130", "142"]).await;
    let list = seed_list(&state, owner, "Julix", "strict", &[ids["142"], ids["130"]]).await;
    seed_reader_prerequisites(&state, &[(ids["130"], ids["142"])]).await;
    let (_unrelated, unrelated_ids) = seed_thread(
        &state,
        owner,
        fixture::UNRELATED_FIXTURE_THREAD,
        2,
        &[fixture::UNRELATED_FIXTURE_ISSUE_NO],
    )
    .await;

    let (status, graph) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    assert_eq!(graph["status"], "cycle");

    let repair = json!({
        "action": "delete_list",
        "list_id": list,
        "confirm": true
    });
    let (status, applied) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(repair.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{applied}");
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["status_after"], "ok");

    // Retrying the same confirm after the constraint was already removed must be
    // safe and idempotent: no 500, no corruption, graph remains healthy.
    let (status, retried) = send(
        &state,
        auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(repair),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retried}");
    assert_eq!(retried["status_after"], "ok");
    assert_eq!(retried["applied"], false);
    assert_eq!(retried["removed"], "Constraint already removed");

    // The original receipt is owner-scoped: it must not make the same absent
    // identifier look successfully repaired to another reader.
    let (status, foreign_retry) = send(
        &state,
        other_auth,
        "POST",
        "/api/v2/reading-graph/repairs",
        Some(json!({"action": "delete_list", "list_id": list, "confirm": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{foreign_retry}");

    let (status, graph_after) = send(&state, auth, "GET", "/api/v2/reading-graph", None).await;
    assert_eq!(status, StatusCode::OK, "{graph_after}");
    assert_eq!(graph_after["status"], "ok");

    let (status, eligible) =
        send(&state, auth, "GET", "/api/v2/roll/eligible-issue-ids", None).await;
    assert_eq!(status, StatusCode::OK, "{eligible}");
    let eligible_ids: Vec<i32> = eligible["issue_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    assert!(eligible_ids.contains(&unrelated_ids["1"]));

    let conn = state.pool.get().await.unwrap();
    let list_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM custom_cbl_lists WHERE id=$1",
            &[&list],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        list_count, 0,
        "repair must not re-create or duplicate the deleted list"
    );
    let receipt_count: i64 = conn
        .query_one(
            "SELECT count(*) FROM events
             WHERE user_id=$1 AND type='reading_graph_repair'
               AND context::jsonb @> $2::text::jsonb",
            &[
                &owner,
                &json!({"action": "delete_list", "list_id": list}).to_string(),
            ],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(receipt_count, 1, "retry must not write another receipt");
}

#[tokio::test]
async fn current_authority_deletable_and_bridge_detaches() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "del-current").await;
    let auth = (token.as_str(), csrf.as_str());
    let list = seed_list(&state, owner, "Current", "loose", &[]).await;
    let plan = seed_plan(&state, owner, "Plan", list).await;
    let path = format!("/api/v2/reading-lists/{list}");
    let (status, _) = send(&state, auth, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The retired Plan bridge detaches in the same transaction; the plan
    // row and its source provenance survive as history (#3678, #3679 owns
    // the eventual physical schema retirement).
    let conn = state.pool.get().await.unwrap();
    let plan_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM continuity_plans WHERE id=$1)",
            &[&plan],
        )
        .await
        .unwrap()
        .get(0);
    assert!(plan_exists);
    let bridge: Option<i32> = conn
        .query_one(
            "SELECT custom_cbl_list_id FROM reading_plan_sources WHERE plan_id=$1",
            &[&plan],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(bridge, None);
}

#[tokio::test]
async fn superseded_list_deletable() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "del-super").await;
    let auth = (token.as_str(), csrf.as_str());
    let conn = state.pool.get().await.unwrap();
    let list = seed_list(&state, owner, "S", "loose", &[]).await;
    let other = seed_list(&state, owner, "O", "loose", &[]).await;
    let plan = seed_plan(&state, owner, "Plan", other).await;
    let retired = format!("custom-cbl:{list}");
    let current = format!("custom-cbl:{other}");
    conn.execute("UPDATE reading_plan_sources SET raw_source_path=$1, custom_cbl_list_id=$2 WHERE plan_id=$3 AND raw_source_path='fixture://Plan'", &[&current, &other, &plan]).await.unwrap();
    conn.execute("INSERT INTO reading_plan_sources (plan_id,raw_source_path,custom_cbl_list_id,recorded_at) VALUES ($1,$2,NULL,NOW())", &[&plan, &retired]).await.unwrap();
    let path = format!("/api/v2/reading-lists/{list}");
    let (status, _) = send(&state, auth, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn legacy_orphan_deletable_and_bridge_detaches() {
    let Some((state, _db)) = database().await else {
        return;
    };
    let (token, csrf, owner) = register(&state, "del-orphan").await;
    let auth = (token.as_str(), csrf.as_str());
    let conn = state.pool.get().await.unwrap();
    let list: i32 = conn.query_one("INSERT INTO custom_cbl_lists (user_id,name,mode,created_at,updated_at) VALUES ($1,'X','loose',NOW(),NOW()) RETURNING id", &[&owner]).await.unwrap().get(0);
    let plan: i32 = conn.query_one("INSERT INTO continuity_plans (user_id,name,ordering_mode,nodes_json,lanes_json,created_at,updated_at) VALUES ($1,'P','strict_sequential','[]'::json,'[]'::json,NOW(),NOW()) RETURNING id", &[&owner]).await.unwrap().get(0);
    conn.execute("INSERT INTO reading_plan_sources (plan_id,raw_source_path,custom_cbl_list_id,recorded_at) VALUES ($1,$2,NULL,NOW())", &[&plan, &format!("custom-cbl:{list}")]).await.unwrap();
    let path = format!("/api/v2/reading-lists/{list}");
    let (status, _) = send(&state, auth, "DELETE", &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let plan_exists: bool = conn
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM continuity_plans WHERE id=$1)",
            &[&plan],
        )
        .await
        .unwrap()
        .get(0);
    assert!(plan_exists);
}
