use super::super::{CreatorLibrary, OwnedIssue};
use super::*;
use crate::affinity::{AffinityStatus, DEFAULT_ESTIMATE};
use chrono::{TimeZone, Utc};
use std::collections::{HashMap, HashSet};
 
fn credit(external_id: i64, roles: &[&str], name: &str) -> CreatorCredit {
    CreatorCredit {
        external_id,
        roles: roles.iter().map(|r| r.to_string()).collect(),
        display_name: name.to_string(),
    }
}
 
fn owned(id: i64, thread_id: i64) -> OwnedIssue {
    OwnedIssue {
        id,
        status: "read".to_string(),
        thread_id,
        thread_title: format!("Series {thread_id}"),
        issue_number: "1".to_string(),
        queue_position: 1,
        position: 1,
    }
}
 
fn library(
    issues: Vec<OwnedIssue>,
    credits: HashMap<i64, Vec<CreatorCredit>>,
    ratings: HashMap<i64, f64>,
    timestamps: HashMap<i64, i64>,
) -> CreatorLibrary {
    let issue_index = issues
        .iter()
        .enumerate()
        .map(|(i, issue)| (issue.id, i))
        .collect();
    CreatorLibrary {
        issues,
        issue_index,
        credits,
        ratings,
        rating_timestamps: timestamps
            .into_iter()
            .map(|(id, secs)| (id, Utc.timestamp_opt(secs, 0).unwrap()))
            .collect(),
        metadata_issues: HashSet::new(),
        missing_rating_causes: HashMap::new(),
        coverage_override: None,
    }
}
 
#[test]
fn creator_features_map_roles_to_namespaces() {
    let features = creator_features(&credit(
        100,
        &["writer", "Cover Artist", "writer", " "],
        "Writer One",
    ));
    let namespaces: Vec<&str> = features.iter().map(|f| f.namespace.as_str()).collect();
    assert_eq!(namespaces, vec!["creator:cover", "creator:writer"]);
    assert!(features.iter().all(|f| f.stable_id == "100"));
    assert!(features.iter().all(|f| f.display_label == "Writer One"));
    assert!(features.iter().all(|f| f.source == "creator-credits"));
}
 
#[test]
fn rated_history_keeps_rated_only_and_marks_missing_metadata() {
    let lib = library(
        vec![owned(1, 10), owned(2, 10), owned(3, 20)],
        HashMap::from([(1, vec![credit(100, &["writer"], "Writer One")])]),
        HashMap::from([(1, 5.0), (2, 3.0)]),
        HashMap::from([(1, 1_700_000_100), (2, 1_700_000_200)]),
    );
    let history = rated_history(
        &lib,
        &HashMap::new(),
        &HashMap::new(),
        &super::super::affinity_identity::ProviderIdentityIndex::default(),
    );
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].issue_id, "1");
    assert_eq!(history[0].rated_at, 1_700_000_100);
    assert_eq!(history[0].series_id.as_deref(), Some("10"));
    assert_eq!(
        history[0].read_status,
        crate::affinity::IssueReadStatus::Read
    );
    assert_eq!(
        history[0].features,
        vec![AffinityFeature::new(
            "creator:writer",
            "100",
            "Writer One",
            "creator-credits"
        )]
    );
    // Issue 2 is rated but has no credit evidence: still a history
    // row, with no fabricated features.
    assert_eq!(history[1].issue_id, "2");
    assert!(history[1].features.is_empty());
}
 
#[test]
fn resolve_target_maps_suppressed_duplicate_to_canonical() {
    let lib = library(
        vec![owned(1, 10)],
        HashMap::from([(1, vec![credit(100, &["writer"], "Writer One")])]),
        HashMap::new(),
        HashMap::new(),
    );
    let canonical: HashMap<i64, i64> = HashMap::from([(1, 1), (2, 1)]);
    let (id, features, owned) = resolve_target(
        &lib,
        &HashMap::new(),
        &canonical,
        &HashMap::new(),
        &super::super::affinity_identity::ProviderIdentityIndex::default(),
        2,
    );
    assert_eq!(id, "1");
    assert!(owned);
    assert_eq!(features.len(), 1);
    assert_eq!(features[0].stable_id, "100");
    let (id, features, owned) = resolve_target(
        &lib,
        &HashMap::new(),
        &canonical,
        &HashMap::new(),
        &super::super::affinity_identity::ProviderIdentityIndex::default(),
        99,
    );
    assert_eq!(id, "99");
    assert!(!owned);
    assert!(features.is_empty());
}
 
#[tokio::test]
async fn creator_loading_maps_history_and_target_to_disposable_postgres() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let connection = checkout(&state).await expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9101, 'affinity-a'), (9102, 'affinity-b');
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
              VALUES (9305, 9101, 'Series A', 0, 1, 'active', 6),
                     (9306, 9101, 'Series A Dup', 0, 2, 'active', 1),
                     (9401, 9102, 'Series B', 0, 1, 'active', 1);
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                  (9028, 9305, '1', 'read', NOW(), 1),
                  (9029, 9305, '2', 'read', NOW(), 2),
                  (9030, 9305, '3', 'read', NOW(), 3),
                  (9031, 9305, '4', 'read', NOW(), 4),
                  (9032, 9305, '5', 'unread', NOW(), 5),
                  (9033, 9306, '5', 'unread', NOW(), 1),
                  (9402, 9401, '1', 'read', NOW(), 1);
             INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
                  (9501, 'comicvine', 'issue', '9028001', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                  (9502, 'comicvine', 'issue', '9029001', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                  (9503, 'comicvine', 'issue', '9030001', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW()),
                  (9504, 'comicvine', 'issue', '9032001', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"},{\"id\":300,\"name\":\"Cover Artist\",\"role\":\"cover\"}]}'::jsonb, NOW(), NOW()),
                  (9505, 'comicvine', 'issue', '9402001', '{\"creator_credits\":[{\"id\":999,\"name\":\"Other Writer\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW());
             INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at, evidence_json) VALUES
                  (9028, 9501, 'confirmed', NOW(), NOW(), '{}'::json),
                  (9029, 9502, 'confirmed', NOW(), NOW(), '{}'::json),
                  (9030, 9503, 'confirmed', NOW(), NOW(), '{}'::json),
                  (9032, 9504, 'confirmed', NOW(), NOW(), '{}'::json),
                  (9033, 9504, 'confirmed', NOW(), NOW(), '{}'::json),
                  (9402, 9505, 'confirmed', NOW(), NOW(), '{}'::json);
             INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) VALUES
                  ('rate', '2023-12-01T00:00:00Z', 9305, 9028, 1, 9101),
                  ('rate', '2024-01-01T00:00:00Z', 9305, 9028, 5, 9101),
                  ('rate', '2024-01-02T00:00:00Z', 9305, 9029, 5, 9101),
                  ('rate', '2024-01-03T00:00:00Z', 9305, 9030, 4, 9101),
                  ('rate', '2024-01-04T00:00:00Z', 9305, 9031, 3, 9101),
                  ('rate', '2024-01-05T00:00:00Z', 9401, 9402, 2, 9102);",
        )
        .await
        .expect("seed affinity fixture");
    drop(connection);
 
    // Target passed as the suppressed duplicate copy (9033) resolves
    // to the canonical issue (9032) and its credits.
    let input = load_creator_affinity_input(&state, 9101, 9033)
        .await
        .expect("load reader A affinity input");
    assert_eq!(input.target_issue_id, "9032");
    assert!(input.target_owned);
    let target_keys: Vec<(&str, &str)> = input
        .target_features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    assert_eq!(
        target_keys,
        vec![("creator:cover", "300"), ("creator:writer", "100")]
    );
    assert_eq!(input.history.len(), 4);
    let first = &input.history[0];
    assert_eq!(first.issue_id, "9028");
    // Latest authoritative rating wins over the earlier 1-star event.
    assert_eq!(first.rating, 5.0);
    assert_eq!(first.series_id.as_deref(), Some("9305"));
    // Issue 9031 is rated with no credit metadata: row stays, features empty.
    let bare = input
        .history
        .iter()
        .find(|r| r.issue_id == "9031")
        .expect("bare rated row");
    assert!(bare.features.is_empty());
 
    // End to end through the core: mean 4.25 over (5,5,4,3), writer
    // effect (0.75+0.75-0.25)/(3+2)=0.25, cover unknown in history.
    let config = AffinityConfig {
        shrinkage: 2.0,
        ..AffinityConfig::default()
    };
    let prediction = input.predict(config.clone());
    assert_eq!(prediction.status, AffinityStatus::Ready);
    assert!((prediction.estimate.unwrap() - 4.5).abs() < 1e-9);
    assert_eq!(prediction.matching_evidence_issues, 3);
    approx_coverage(&prediction);
 
    // Reader B's history is B-only (their own writer 999), and A's
    // target issue contributes no features: no cross-reader leak,
    // and the core reports insufficient evidence for B's target.
    let foreign = load_creator_affinity_input(&state, 9102, 9032)
        .await
        .expect("load reader B affinity input");
    assert_eq!(foreign.history.len(), 1);
    assert_eq!(foreign.history[0].issue_id, "9402");
    assert_eq!(foreign.history[0].features[0].stable_id, "999");
    assert!(foreign.target_features.is_empty());
    assert!(!foreign.target_owned);
    assert_eq!(foreign.target_issue_id, "9032");
    let foreign_pred = foreign.predict(config);
    assert_eq!(foreign_pred.status, AffinityStatus::InsufficientEvidence);
    assert_eq!(foreign_pred.estimate, Some(DEFAULT_ESTIMATE));
}
 
#[tokio::test]
async fn affinity_loader_jit_setting_does_not_leak_to_the_pool() {
    // The loader disables JIT with `SET LOCAL` inside its read
    // transaction (#7023 bullet 6). A one-connection pool makes the
    // leak check deterministic: the connection handed back after the
    // load is the same session the loader ran on, so a session-level
    // `SET` (instead of `SET LOCAL`) would show up here. No
    // wall-clock assertion: timing varies by host, the transaction
    // scope of the setting does not.
    let state = crate::test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let connection = checkout(&state).await expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9101, 'affinity-jit');
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
              VALUES (9305, 9101, 'Series A', 0, 1, 'active', 2);
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                  (9028, 9305, '1', 'read', NOW(), 1),
                  (9032, 9305, '2', 'unread', NOW(), 2);
             INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
                  (9501, 'comicvine', 'issue', 'cv-9028', '{\"creator_credits\":[{\"id\":100,\"name\":\"Writer One\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW());
             INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at, evidence_json)
              VALUES (9028, 9501, 'confirmed', NOW(), NOW(), '{}'::json);
             INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) VALUES
                  ('rate', '2024-01-01T00:00:00Z', 9305, 9028, 5, 9101);",
        )
        .await
        .expect("seed affinity jit fixture");
    let jit_before: String = connection
        .query_one("SELECT current_setting('jit')", &[])
        .await
        .expect("jit setting before load")
        .get(0);
    drop(connection);
 
    let input = load_creator_affinity_input(&state, 9101, 9032)
        .await
        .expect("load affinity input");
    assert!(input.target_owned);
    assert_eq!(input.history.len(), 1);
 
    let connection = checkout(&state).await expect("post-load connection");
    let jit_after: String = connection
        .query_one("SELECT current_setting('jit')", &[])
        .await
        .expect("jit setting after load")
        .get(0);
    assert_eq!(jit_before, jit_after);
}
 
#[tokio::test]
async fn explain_scoped_load_no_json_parsing() {
    let (state, _token, _csrf, _user_id, _guard) = setup_user("explain-test").await;
    let _guard = reset_for_test(&state).await;
 
    let conn = state.pool.get().await.unwrap();
 
    // Run EXPLAIN ANALYZE on the scoped load query
    let explain_output = conn
        .query(
            "EXPLAIN ANALYZE WITH target_identity AS (SELECT MIN(m.external_identity_id::bigint) AS identity_id FROM issue_external_identity_mappings m JOIN external_identities e ON e.id = m.external_identity_id WHERE m.issue_id::bigint = $2::bigint AND m.status = 'confirmed' AND e.provider = 'comicvine' AND e.entity_type = 'issue') SELECT i.id::bigint, i.status, i.thread_id::bigint, i.issue_number, t.title, t.queue_position::bigint, i.position::bigint FROM issues i JOIN threads t ON t.id = i.thread_id WHERE t.user_id = $1 AND i.merged_into_issue_id IS NULL AND (i.id::bigint = $2::bigint OR EXISTS (SELECT 1 FROM events ev WHERE ev.issue_id = i.id AND ev.type = 'rate' AND ev.rating IS NOT NULL AND ev.context->>'undone_by_snapshot_id' IS NULL) OR EXISTS (SELECT 1 FROM issue_external_identity_mappings m JOIN target_identity ti ON ti.identity_id IS NOT NULL AND m.external_identity_id::bigint = ti.identity_id WHERE m.issue_id = i.id AND m.status = 'confirmed')) ORDER BY i.id::bigint LIMIT $3",
            &[&1, &9032, &100_001],
        )
        .await
        .expect("explain query");
 
    // Check that the plan does not contain JSON parsing steps
    let has_json_parse = explain_output
        .iter()
        .any(|row| row.get::<_, String>(0).contains("jsonb") || row.get::<_, String>(0).contains("JSON"));
 
    assert!(!has_json_parse, "EXPLAIN shows JSON parsing steps, which should not exist");
}