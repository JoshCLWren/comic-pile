//! Pre-change/post-change parity for the `issue_volume_rows` evidence projection.
//!
//! #6689 replaced the two confirmed-mapping UNION branches with one join. These
//! fixtures compare the pre-change statement with the current snapshot in both
//! directions across every evidence shape, keep the unchanged thread-series and
//! catalog fallbacks in the comparison, and re-run the canonical eligibility
//! evaluator over both evidence sets so no Roll/Reading List candidate changes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::MutexGuard;

use crate::db;
use crate::option_inputs::{self, SnapshotRows};
use crate::test_support;
use crate::AppState;

/// Literal pre-#6689 `issue_volume_rows`: the two confirmed-mapping branches
/// followed by the unchanged thread-series and catalog fallbacks, over the same
/// owner scope as the snapshot's `owned_threads`/`owned_issues` CTEs.
const PRE_CHANGE_ISSUE_VOLUMES: &str = r#"
WITH owned_threads AS MATERIALIZED (
    SELECT id FROM threads WHERE user_id = $1
),
owned_issues AS MATERIALIZED (
    SELECT i.id, i.thread_id, i.catalog_issue_id
    FROM issues i JOIN owned_threads t ON t.id = i.thread_id
    WHERE i.merged_into_issue_id IS NULL
),
issue_volume_rows AS (
    SELECT DISTINCT i.id AS issue_id, ei.provider, ei.external_id
    FROM owned_issues i
    JOIN issue_external_identity_mappings ieim ON ieim.issue_id = i.id AND ieim.status = 'confirmed'
    JOIN external_identities ei ON ei.id = ieim.external_identity_id
    WHERE ei.entity_type = 'series'
    UNION
    SELECT DISTINCT i.id AS issue_id, ei.provider,
           COALESCE(
               NULLIF(ei.metadata_json->>'volume_id', ''),
               NULLIF(ei.metadata_json->'volume'->>'id', '')
           ) AS external_id
    FROM owned_issues i
    JOIN issue_external_identity_mappings ieim ON ieim.issue_id = i.id AND ieim.status = 'confirmed'
    JOIN external_identities ei ON ei.id = ieim.external_identity_id
    WHERE COALESCE(NULLIF(ei.metadata_json->>'volume_id', ''), NULLIF(ei.metadata_json->'volume'->>'id', '')) IS NOT NULL
    UNION
    SELECT DISTINCT i.id AS issue_id, ei.provider, ei.external_id
    FROM owned_issues i
    JOIN thread_external_series_mappings tesm ON tesm.thread_id = i.thread_id AND tesm.status = 'confirmed'
    JOIN external_identities ei ON ei.id = tesm.external_identity_id
    WHERE ei.entity_type = 'series'
    UNION
    SELECT i.id AS issue_id, e.provider, e.external_id
    FROM owned_issues i
    JOIN catalog_issues ci ON ci.id = i.catalog_issue_id
    JOIN catalog_series s ON s.id = ci.catalog_series_id
    JOIN external_identities e ON e.id = s.canonical_external_identity_id
)
SELECT issue_id, provider, external_id FROM issue_volume_rows
"#;

fn snapshot_statement() -> String {
    format!(
        "WITH me AS (SELECT $1::int AS user_id),\n{},\n{}\nSELECT value::text FROM snapshot",
        super::snapshot_ctes(),
        super::snapshot_projection()
    )
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
struct IssueVolume {
    issue_id: i32,
    provider: String,
    external_id: String,
}

#[derive(Deserialize)]
struct SnapshotIssueVolumes {
    issue_volumes: Vec<IssueVolume>,
}

fn comicvine(ids: &[&str]) -> BTreeSet<(String, String)> {
    ids.iter()
        .map(|id| ("comicvine".to_string(), id.to_string()))
        .collect()
}

fn volume_map(rows: &[IssueVolume]) -> BTreeMap<i32, BTreeSet<(String, String)>> {
    let mut map: BTreeMap<i32, BTreeSet<(String, String)>> = BTreeMap::new();
    for row in rows {
        map.entry(row.issue_id)
            .or_default()
            .insert((row.provider.clone(), row.external_id.clone()));
    }
    map
}

fn sorted(rows: &[IssueVolume]) -> Vec<IssueVolume> {
    let mut rows = rows.to_vec();
    rows.sort();
    rows
}

/// One reader exercises every issue-mapping evidence shape while the second
/// reader owns the same confirmed external identity, so isolation is literal.
async fn parity_fixture() -> (Arc<AppState>, MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("parity connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (9101, 'parity-a', NOW()), (9102, 'parity-b', NOW());

        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
            (8001, 'comicvine', 'series', '4050-1001', '{}'::json, NOW(), NOW()),
            (8002, 'comicvine', 'issue', '4050-2002', '{"volume_id":"2002"}'::json, NOW(), NOW()),
            (8003, 'comicvine', 'issue', '4050-2003', '{"volume":{"id":"2003"}}'::json, NOW(), NOW()),
            (8004, 'comicvine', 'series', '4050-3001', '{}'::json, NOW(), NOW()),
            (8005, 'comicvine', 'series', '4050-4000', '{}'::json, NOW(), NOW()),
            (8006, 'comicvine', 'issue', '4050-4001', '{"volume_id":"4000"}'::json, NOW(), NOW()),
            (8007, 'comicvine', 'issue', '4050-5000', '{}'::json, NOW(), NOW()),
            (8008, 'comicvine', 'series', '4050-5001', '{}'::json, NOW(), NOW()),
            (8009, 'comicvine', 'series', '4050-6001', '{}'::json, NOW(), NOW()),
            (8010, 'comicvine', 'series', '4050-7001', '{}'::json, NOW(), NOW()),
            (8011, 'comicvine', 'issue', '4050-8000',
                '{"volume_id":"8001","volume":{"id":"8002"}}'::json, NOW(), NOW()),
            (8012, 'comicvine', 'issue', '4050-8003',
                '{"volume_id":"","volume":{"id":"8003"}}'::json, NOW(), NOW()),
            (8013, 'comicvine', 'issue', '4050-8004', '{"volume_id":"","volume":{}}'::json, NOW(), NOW()),
            (8020, 'comicvine', 'series', '4050-9001', '{}'::json, NOW(), NOW());

        INSERT INTO catalog_series (id, canonical_external_identity_id, created_at, updated_at)
        VALUES (1001, 8010, NOW(), NOW());
        INSERT INTO catalog_issues
            (id, canonical_external_identity_id, catalog_series_id, created_at, updated_at)
        VALUES (9001, 8007, 1001, NOW(), NOW());

        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at, catalog_series_id)
        VALUES
            (9201, 9101, 'A main', 11, 1, 'active', NOW(), NULL),
            (9212, 9101, 'A thread fallback', 1, 2, 'active', NOW(), NULL),
            (9401, 9102, 'B only', 2, 1, 'active', NOW(), NULL);

        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position, catalog_issue_id)
        VALUES
            (9201, 9201, '1', 'unread', NOW(), 1, NULL),
            (9202, 9201, '2', 'unread', NOW(), 2, NULL),
            (9203, 9201, '3', 'unread', NOW(), 3, NULL),
            (9204, 9201, '4', 'unread', NOW(), 4, NULL),
            (9205, 9201, '5', 'unread', NOW(), 5, NULL),
            (9206, 9201, '6', 'unread', NOW(), 6, NULL),
            (9207, 9201, '7', 'unread', NOW(), 7, NULL),
            (9208, 9201, '8', 'unread', NOW(), 8, 9001),
            (9209, 9201, '9', 'unread', NOW(), 9, NULL),
            (9210, 9201, '10', 'unread', NOW(), 10, NULL),
            (9211, 9201, '11', 'unread', NOW(), 11, NULL),
            (9212, 9212, '1', 'unread', NOW(), 1, NULL),
            (9401, 9401, '1', 'unread', NOW(), 1, NULL),
            (9402, 9401, '2', 'unread', NOW(), 2, NULL);

        INSERT INTO issue_external_identity_mappings
            (id, issue_id, external_identity_id, status, evidence_source, evidence_json,
             created_at, updated_at)
        VALUES
            (9301, 9201, 8001, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9302, 9202, 8002, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9303, 9203, 8003, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9304, 9204, 8004, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9305, 9205, 8005, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9306, 9205, 8006, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9307, 9206, 8007, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9308, 9207, 8008, 'candidate', 'parity', '{}'::json, NOW(), NOW()),
            (9309, 9209, 8011, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9310, 9210, 8012, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9311, 9211, 8013, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9312, 9401, 8020, 'confirmed', 'parity', '{}'::json, NOW(), NOW()),
            (9313, 9402, 8001, 'confirmed', 'parity', '{}'::json, NOW(), NOW());

        INSERT INTO thread_external_series_mappings
            (id, thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES
            (9601, 9212, 8009, 'confirmed', 'parity', NOW(), NOW()),
            (9602, 9201, 8001, 'candidate', 'parity', NOW(), NOW());

        INSERT INTO custom_cbl_lists
            (id, user_id, name, created_at, updated_at, mode)
        VALUES
            (9301, 9101, 'A strict', NOW(), NOW(), 'strict'),
            (9302, 9102, 'B loose', NOW(), NOW(), 'loose');
        INSERT INTO custom_cbl_entries
            (id, list_id, issue_id, position, created_at, gate, skipped)
        VALUES
            (9501, 9301, 9201, 1, NOW(), 'none', false),
            (9502, 9301, 9202, 2, NOW(), 'after_previous', false),
            (9601, 9302, 9401, 1, NOW(), 'none', false),
            (9602, 9302, 9402, 2, NOW(), 'hold', false);
        INSERT INTO dependencies
            (id, created_at, source_issue_id, target_issue_id, origin, classification, provenance)
        VALUES (9701, NOW(), 9202, 9204, 'reader', 'A', 'parity fixture');
        INSERT INTO collection_exclusions
            (id, user_id, provider, external_volume_id, created_at)
        VALUES (9801, 9101, 'comicvine', '4050-1001', NOW());
        "#,
    )
    .await
    .expect("seed parity fixture");
    drop(conn);
    (state, guard)
}

async fn old_issue_volumes<C: deadpool_postgres::GenericClient>(
    conn: &C,
    user_id: i32,
) -> Vec<IssueVolume> {
    conn.query(PRE_CHANGE_ISSUE_VOLUMES, &[&user_id])
        .await
        .expect("pre-change issue volumes")
        .into_iter()
        .map(|row| IssueVolume {
            issue_id: row.get(0),
            provider: row.get(1),
            external_id: row.get(2),
        })
        .collect()
}

async fn snapshot_json<C: deadpool_postgres::GenericClient>(conn: &C, user_id: i32) -> String {
    conn.query_one(&snapshot_statement(), &[&user_id])
        .await
        .expect("snapshot row")
        .get(0)
}

fn frontier_shape(inputs: &crate::reading_constraints::ValidatedReadingInputs) -> Vec<(i32, i32)> {
    inputs
        .eligible_frontiers()
        .expect("eligible frontiers")
        .iter()
        .map(|frontier| (frontier.queue_position, frontier.issue_id))
        .collect()
}

fn blocker_shape(
    inputs: &crate::reading_constraints::ValidatedReadingInputs,
) -> Vec<(i32, i32, usize)> {
    inputs
        .frontier_blockers()
        .expect("frontier blockers")
        .iter()
        .map(|frontier| {
            (
                frontier.queue_position,
                frontier.issue_id,
                frontier.unsatisfied.len(),
            )
        })
        .collect()
}

#[tokio::test]
async fn issue_volume_evidence_matches_pre_change_union_in_both_directions() {
    let (state, _guard) = parity_fixture().await;
    let mut conn = db::checkout(&state).await.expect("parity connection");
    let tx = conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()
        .await
        .expect("parity transaction");

    for (user_id, expected, expected_rows) in [
        (
            9101,
            BTreeMap::from([
                (9201, comicvine(&["4050-1001"])),
                (9202, comicvine(&["2002"])),
                (9203, comicvine(&["2003"])),
                (9204, comicvine(&["4050-3001"])),
                (9205, comicvine(&["4050-4000", "4000"])),
                (9208, comicvine(&["4050-7001"])),
                (9209, comicvine(&["8001"])),
                (9210, comicvine(&["8003"])),
                (9212, comicvine(&["4050-6001"])),
            ]),
            10,
        ),
        (
            9102,
            BTreeMap::from([
                (9401, comicvine(&["4050-9001"])),
                (9402, comicvine(&["4050-1001"])),
            ]),
            2,
        ),
    ] {
        let old_rows = old_issue_volumes(&tx, user_id).await;
        let encoded = snapshot_json(&tx, user_id).await;
        let new: SnapshotIssueVolumes =
            serde_json::from_str(&encoded).expect("decode issue volumes");

        // Both directions: exact rows, not merely equal counts. #7578: the
        // volume now comes from comicvine_issues, which only issue
        // identities have. The fixture mirrors production (every issue
        // identity's metadata volume is bare digits and equal to its typed
        // row; series identities carry no stray metadata volume), so the
        // pre-change and post-change evidence rows are identical.
        assert_eq!(
            sorted(&old_rows),
            sorted(&new.issue_volumes),
            "reader {user_id} evidence rows changed"
        );
        assert_eq!(
            volume_map(&new.issue_volumes),
            expected,
            "reader {user_id} evidence shape"
        );
        assert_eq!(
            new.issue_volumes.len(),
            expected_rows,
            "reader {user_id} rows"
        );
    }

    let a = volume_map(
        &serde_json::from_str::<SnapshotIssueVolumes>(&snapshot_json(&tx, 9101).await)
            .expect("A volumes")
            .issue_volumes,
    );
    let b = volume_map(
        &serde_json::from_str::<SnapshotIssueVolumes>(&snapshot_json(&tx, 9102).await)
            .expect("B volumes")
            .issue_volumes,
    );
    // Missing metadata, unconfirmed mappings and empty/null metadata stay
    // unknown; flat volume_id wins over nested volume.id; thread mapping is
    // confirmed-only; catalog fallback survives.
    for unknown in [9206, 9207, 9211] {
        assert!(
            !a.contains_key(&unknown),
            "issue {unknown} invented evidence"
        );
    }
    assert!(a.keys().all(|id| (9201..=9212).contains(id)));
    assert!(b.keys().all(|id| (9401..=9402).contains(id)));
    assert_eq!(a.get(&9209), Some(&comicvine(&["8001"])));
    assert_eq!(a.get(&9210), Some(&comicvine(&["8003"])));

    tx.rollback().await.expect("rollback parity transaction");
}

#[tokio::test]
async fn issue_volume_evidence_keeps_canonical_eligibility_candidates() {
    let (state, _guard) = parity_fixture().await;
    let conn = db::checkout(&state).await.expect("eligibility connection");

    for user_id in [9101, 9102] {
        let old_rows = old_issue_volumes(&conn, user_id).await;
        let encoded = snapshot_json(&conn, user_id).await;
        let new_snapshot: SnapshotRows =
            serde_json::from_str(&encoded).expect("decode new snapshot");
        let mut value: serde_json::Value =
            serde_json::from_str(&encoded).expect("decode snapshot json");
        // The pre-change rows ride the current array wire format (#7783):
        // the parity claim is about the evidence values, not the encoding.
        value["issue_volumes"] = serde_json::Value::Array(
            old_rows
                .iter()
                .map(|row| serde_json::json!([row.issue_id, row.provider, row.external_id]))
                .collect(),
        );
        let old_snapshot: SnapshotRows =
            serde_json::from_value(value).expect("decode old snapshot");

        let old_inputs =
            option_inputs::assemble_snapshot(old_snapshot).expect("assemble pre-change snapshot");
        let new_inputs =
            option_inputs::assemble_snapshot(new_snapshot).expect("assemble current snapshot");
        old_inputs
            .require_resolved()
            .expect("old snapshot resolved");
        new_inputs
            .require_resolved()
            .expect("new snapshot resolved");
        assert_eq!(
            old_inputs.excluded_issue_ids, new_inputs.excluded_issue_ids,
            "reader {user_id} exclusions changed"
        );
        if user_id == 9101 {
            assert_eq!(
                new_inputs
                    .excluded_issue_ids
                    .iter()
                    .copied()
                    .collect::<Vec<_>>(),
                vec![9201]
            );
        } else {
            assert!(new_inputs.excluded_issue_ids.is_empty());
        }

        let old_validated =
            option_inputs::validated_contained(old_inputs).expect("validate old snapshot");
        let new_validated =
            option_inputs::validated_contained(new_inputs).expect("validate new snapshot");
        assert_eq!(
            frontier_shape(&old_validated),
            frontier_shape(&new_validated),
            "reader {user_id} eligible frontiers changed"
        );
        assert_eq!(
            blocker_shape(&old_validated),
            blocker_shape(&new_validated),
            "reader {user_id} frontier blockers changed"
        );
        assert!(
            !frontier_shape(&new_validated).is_empty(),
            "reader {user_id} fixture must exercise a frontier"
        );
    }
}

/// #7578: a `4050-` prefixed metadata volume is not a bare ComicVine number.
/// The typed import leaves `volume_comicvine_id` empty, so the issue gets no
/// metadata volume evidence. This pins that choice: a writer that stores the
/// prefixed form must fail this test instead of silently losing exclusions.
#[tokio::test]
async fn prefixed_metadata_volume_gives_no_volume_evidence() {
    let (state, _guard) = parity_fixture().await;
    let conn = db::checkout(&state).await.expect("prefix connection");
    conn.batch_execute(
        r#"
        INSERT INTO external_identities
            (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
            (8030, 'comicvine', 'issue', '4000-8030', '{"volume_id":"4050-9300"}'::json, NOW(), NOW());
        INSERT INTO issues
            (id, thread_id, issue_number, status, created_at, position, catalog_issue_id)
        VALUES (9230, 9201, '30', 'unread', NOW(), 30, NULL);
        INSERT INTO issue_external_identity_mappings
            (id, issue_id, external_identity_id, status, evidence_source, evidence_json,
             created_at, updated_at)
        VALUES (9330, 9230, 8030, 'confirmed', 'parity', '{}'::json, NOW(), NOW());
        "#,
    )
    .await
    .expect("seed prefixed volume");

    let typed: Option<i64> = conn
        .query_opt(
            "SELECT volume_comicvine_id FROM comicvine_issues WHERE external_identity_id = 8030",
            &[],
        )
        .await
        .expect("typed volume")
        .and_then(|row| row.get(0));
    assert_eq!(typed, None, "a prefixed volume must not become a typed volume");

    let new: SnapshotIssueVolumes =
        serde_json::from_str(&snapshot_json(&conn, 9101).await).expect("decode issue volumes");
    assert_eq!(
        volume_map(&new.issue_volumes).get(&9230),
        None,
        "a prefixed metadata volume must give no volume evidence"
    );
}

/// #7783 ships every snapshot row as a fixed-order value array. A tag hit is
/// one of those rows, and it has its own decoder, so decode the real SQL
/// output end to end instead of trusting the projection text alone.
#[tokio::test]
async fn snapshot_tag_hits_decode_from_the_fixed_order_wire_array() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("tag hit connection");
    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES (9901, 'tag-hit', NOW());
        INSERT INTO threads
            (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (9902, 9901, 'Tagged', 1, 1, 'active', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (9903, 9902, '1', 'unread', NOW(), 1);
        INSERT INTO tags
            (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
        VALUES (9904, 'tag', 'tag', 'global', NULL, '#000000', NOW(), NOW());
        INSERT INTO tag_assignments (id, tag_id, target_type, target_id, created_at)
        VALUES (9905, 9904, 'Issue', 9903, NOW());
        INSERT INTO roll_tag_filters
            (user_id, include_mode, include_tag_ids, exclude_tag_ids, updated_at)
        VALUES (9901, 'any', ARRAY[9904], ARRAY[]::integer[], NOW());
        "#,
    )
    .await
    .expect("seed tag hit fixture");

    let encoded = snapshot_json(&conn, 9901).await;
    let snapshot: SnapshotRows =
        serde_json::from_str(&encoded).expect("decode snapshot with tag hits");
    let inputs = option_inputs::assemble_snapshot(snapshot).expect("assemble snapshot");

    assert_eq!(inputs.roll_tag_filter.as_ref().map(|row| row.include_mode.as_str()), Some("any"));
    assert_eq!(
        inputs.roll_filter_issue_tag_hits.get(&9903),
        Some(&BTreeSet::from([9904]))
    );
}
