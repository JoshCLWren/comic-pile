#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7109 production-shape regression: the reported Green Lantern source, its
//! real 234 ordered entries across 17 confirmed ComicVine series, and two
//! same-name volume pairs ("Green Lantern" 2005/2011, "Green Lantern Corps"
//! 2006/2011).
//!
//! Sibling of `cbl_adoption_7109_bounded.rs`, which drives a synthetic
//! 234-entry/17-series grid. That grid has no series identities and no shared
//! series names, so it cannot show whether a large adoption reuses the right
//! volume when the reader already owns the *other* volume of the same name.
//! This test seeds the saved public catalog facts for source 231
//! (`tests/fixtures/cbl/source_231.json`, no reader data) and owns the 2005
//! Green Lantern volume before the commit:
//!
//! - every 2005 entry resolves onto the owned issues (confirmed-series
//!   title/number fallback), so the adoption reuses them instead of
//!   duplicating 66 comics;
//! - every 2011 entry must be created in its own thread even though the
//!   (series name, issue number) keys overlap, because the owned thread is
//!   confirmed to a different ComicVine series;
//! - both unowned "Green Lantern Corps" volumes stay separate threads;
//! - canonical membership keeps the exact source order and no issue appears
//!   in two volumes.
//!
//! The whole commit stays inside the ingress deadline and the measured
//! whole-transaction statement budget, so the incident's shape cannot
//! reintroduce per-entry round trips unnoticed.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{db, router, test_support, AppState};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};
use tower::ServiceExt;

#[path = "fixtures/cbl/production_shape_7109.rs"]
mod production_shape;
use production_shape::*;

/// #7109: the real 234-entry/17-series source adopts in source order without
/// merging a same-name sibling volume into the reader's owned volume.
#[tokio::test]
async fn green_lantern_production_shape_adopts_without_merging_same_name_volumes_7109() {
    let (state, _guard) = database().await;
    let (token, csrf, user_id) =
        test_support::seeded_user::seed_user(&state, "cp-7109-production").await;
    let entries = fixture_entries();
    assert_fixture_shape(&entries);
    seed(&state, &entries, user_id).await;

    let payload = json!({
        "entry_decisions": {},
        "series_decisions": [],
        "series_overrides": [],
        "content_hash": "h-7109p",
        "revision_sha": "rev-7109p",
        "idempotency_key": "7109-production-shape"
    });
    let (status, body) = tokio::time::timeout(
        COMMIT_BUDGET,
        transaction_budget::check_counted(post_commit(&state, &token, &csrf, payload)),
    )
    .await
    .expect("234-entry production-shape adoption exceeded its completion budget");
    assert_eq!(status, StatusCode::CREATED, "{status} {body}");

    // Every 2005 entry reuses an owned issue; the 2011 sibling and the other
    // series are created. Nothing is unresolved or excluded.
    let owned_positions: Vec<i64> = entries_of(&entries, OWNED_SERIES_ID)
        .into_iter()
        .map(|entry| entry["position"].as_i64().unwrap())
        .collect();
    let mut reused: Vec<i64> = body["reused_positions"]
        .as_array()
        .expect("reused positions")
        .iter()
        .map(|value| value.as_i64().unwrap())
        .collect();
    reused.sort_unstable();
    let mut expected_reused = owned_positions.clone();
    expected_reused.sort_unstable();
    assert_eq!(
        reused, expected_reused,
        "every owned 2005 entry must reuse its issue: {body}"
    );
    assert_eq!(
        body["created_positions"].as_array().map(Vec::len),
        Some(ENTRY_COUNT - owned_positions.len()),
        "only the unowned volumes are created: {body}"
    );
    assert_eq!(body["unresolved_positions"], json!([]), "{body}");
    assert_eq!(body["excluded_positions"], json!([]), "{body}");

    let list_id = body["custom_cbl_list_id"].as_i64().expect("list id") as i32;
    let conn = db::checkout(&state).await.expect("verify connection");

    // Canonical membership matches the source's exact ordered external ids.
    let actual: Vec<String> = conn
        .query(
            "SELECT i.external_id FROM custom_cbl_entries e
             JOIN issue_external_identity_mappings m ON m.issue_id=e.issue_id AND m.status='confirmed'
             JOIN external_identities i ON i.id=m.external_identity_id AND i.provider='comicvine'
             WHERE e.list_id=$1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .expect("ordered membership")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let expected: Vec<String> = entries
        .iter()
        .map(|entry| entry["issue_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(actual, expected, "membership must keep exact source order");
    let distinct: i64 = conn
        .query_one(
            "SELECT count(DISTINCT issue_id)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .expect("distinct members")
        .get(0);
    assert_eq!(distinct, ENTRY_COUNT as i64, "one membership per entry");

    // Cleanup evidence must identify inserted rows, not source positions or
    // reused entries. In this fixture only the 2005 volume existed beforehand.
    // The typed rows are the read path; the JSON column stays dual-written
    // complete until its drop step (#7661), so both must agree.
    let row = conn
        .query_one(
            "SELECT (SELECT jsonb_build_object(
                         'issue_ids', COALESCE((
                             SELECT jsonb_agg(ci.issue_id ORDER BY ci.issue_id)
                             FROM cbl_source_link_created_issues ci
                             WHERE ci.link_id = sl.id), '[]'::jsonb),
                         'thread_ids', COALESCE((
                             SELECT jsonb_agg(ct.thread_id ORDER BY ct.thread_id)
                             FROM cbl_source_link_created_threads ct
                             WHERE ct.link_id = sl.id), '[]'::jsonb))),
                    sl.selections_json->'created_artifacts',
                    (SELECT array_agg(e.issue_id ORDER BY e.issue_id)
                     FROM custom_cbl_entries e JOIN issues i ON i.id = e.issue_id
                     WHERE e.list_id = $1 AND i.thread_id <> $2),
                    (SELECT array_agg(id ORDER BY id) FROM threads
                     WHERE user_id = $3 AND id <> $2)
             FROM custom_cbl_source_links sl
             WHERE sl.custom_cbl_list_id = $1 AND sl.user_id = $3",
            &[&list_id, &OWNED_THREAD_ID, &user_id],
        )
        .await
        .expect("per-adoption creation evidence");
    let provenance: Value = row.get(0);
    let dual_written: Value = row.get(1);
    let created_issues: Vec<i32> = row.get(2);
    let created_threads: Vec<i32> = row.get(3);
    assert_eq!(provenance["issue_ids"], json!(created_issues));
    assert_eq!(provenance["thread_ids"], json!(created_threads));
    assert_eq!(
        provenance, dual_written,
        "typed rows and the dual-written JSON agree"
    );

    // The reader's 2005 volume keeps exactly its own issues; the 2011 sibling
    // becomes its own thread with its own numbers, even though both volumes
    // share the name "Green Lantern" and overlapping issue numbers.
    let (owned_id, owned_title, owned_numbers_after) =
        thread_for_series(&conn, user_id, OWNED_SERIES_ID).await;
    assert_eq!(
        owned_id, OWNED_THREAD_ID,
        "2005 volume must not be replaced"
    );
    assert_eq!(owned_title, "Green Lantern (2005)");
    let fixture_owned_numbers = issue_numbers(&entries, OWNED_SERIES_ID);
    assert_eq!(
        owned_numbers_after, fixture_owned_numbers,
        "owned 2005 volume keeps its 66 issues and gains none"
    );
    let (sibling_id, sibling_title, sibling_numbers_after) =
        thread_for_series(&conn, user_id, SIBLING_SERIES_ID).await;
    assert_ne!(
        sibling_id, OWNED_THREAD_ID,
        "2011 entries must not join the 2005 thread"
    );
    assert_eq!(sibling_title, "Green Lantern (2011)", "{body}");
    let expected_sibling = expected_seating(&issue_numbers(&entries, SIBLING_SERIES_ID));
    assert_eq!(
        sibling_numbers_after, expected_sibling,
        "the 2011 volume seats its own 21 numbers (0 after the ordinary run)"
    );

    // Both memberships are disjoint and each 2005/2011 membership points at
    // its own volume, never across.
    let owned_members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             WHERE e.list_id = $1 AND i.thread_id = $2",
            &[&list_id, &OWNED_THREAD_ID],
        )
        .await
        .expect("owned membership")
        .get(0);
    assert_eq!(owned_members, fixture_owned_numbers.len() as i64);
    let sibling_members: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM custom_cbl_entries e
             JOIN issues i ON i.id = e.issue_id
             WHERE e.list_id = $1 AND i.thread_id = $2",
            &[&list_id, &sibling_id],
        )
        .await
        .expect("sibling membership")
        .get(0);
    assert_eq!(sibling_members, expected_sibling.len() as i64);

    // The second same-name pair is unowned: both volumes must still get
    // separate threads sized from their own source series.
    let (corps_2006_id, corps_2006_title, corps_2006_numbers) =
        thread_for_series(&conn, user_id, CORPS_2006_SERIES_ID).await;
    let (corps_2011_id, corps_2011_title, corps_2011_numbers) =
        thread_for_series(&conn, user_id, CORPS_2011_SERIES_ID).await;
    assert_ne!(corps_2006_id, corps_2011_id);
    assert_eq!(corps_2006_title, "Green Lantern Corps (2006)");
    assert_eq!(corps_2011_title, "Green Lantern Corps (2011)");
    let corps_2006_expected = expected_seating(&issue_numbers(&entries, CORPS_2006_SERIES_ID));
    assert_eq!(
        corps_2006_numbers, corps_2006_expected,
        "the 2006 Corps volume seats its own 63 issues"
    );
    assert_eq!(
        corps_2011_numbers.len(),
        entries_of(&entries, CORPS_2011_SERIES_ID).len()
    );
    let corps_2011_expected = expected_seating(&issue_numbers(&entries, CORPS_2011_SERIES_ID));
    assert_eq!(
        corps_2011_numbers, corps_2011_expected,
        "natural seating covers the 2011 Corps numbers including #0"
    );

    // Queue projection: the one owned volume plus the 16 created series fill
    // queue slots 1..=17 with one slot each, all active.
    let mut ranks: Vec<(i32, String)> = conn
        .query(
            "SELECT queue_position, status::text FROM threads WHERE user_id = $1",
            &[&user_id],
        )
        .await
        .expect("queue projection")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    ranks.sort_unstable();
    let positions: Vec<i32> = ranks.iter().map(|(position, _)| *position).collect();
    assert_eq!(
        positions,
        (1..=SERIES_COUNT as i32).collect::<Vec<_>>(),
        "adopted series occupy consecutive Queue slots"
    );
    assert!(
        ranks.iter().all(|(_, status)| status == "active"),
        "adopted threads are active: {ranks:?}"
    );

    // The durable receipt and shared-definition link are what a lost response
    // replays; their absence was the reported symptom.
    let receipt: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM cbl_adoption_receipts WHERE cbl_source_list_id = $1",
            &[&SOURCE_LIST_ID],
        )
        .await
        .expect("receipt count")
        .get(0);
    assert_eq!(receipt, 1, "adoption stores its receipt in the commit tx");
    let shared_link: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM global_cbl_definition_adoptions \
             WHERE custom_cbl_list_id = $1",
            &[&list_id],
        )
        .await
        .expect("shared definition link count")
        .get(0);
    assert_eq!(shared_link, 1, "shared-definition integration must finish");
}
