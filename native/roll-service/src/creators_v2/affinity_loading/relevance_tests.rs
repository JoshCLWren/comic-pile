//! #8357 relevance channels for the scoped affinity loader.

use super::super::manual_creator_id;
use super::*;
use crate::affinity::{AffinityConfig, AffinityStatus};

/// #8357 relevance channels: a rated issue that shares only a manual
/// credit name with the target, and one that shares only an effective
/// tag name, both keep their matching features; an unrelated rated
/// issue keeps its baseline row (rating, mean, history count) but none
/// of its typed, tag or manual metadata is transferred.
#[tokio::test]
async fn manual_and_tag_matches_stay_relevant_while_unrelated_metadata_is_dropped() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let connection = checkout(&state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (9201, 'affinity-relevant');
             INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues)
             VALUES (9501, 9201, 'Target Series', 0, 1, 'active', 1),
                    (9502, 9201, 'Manual Series', 0, 2, 'active', 3),
                    (9503, 9201, 'Tag Series', 0, 3, 'active', 3),
                    (9504, 9201, 'Unrelated Series', 0, 4, 'active', 1);
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES
                 (9601, 9501, '1', 'unread', NOW(), 1),
                 (9611, 9502, '1', 'read', NOW(), 1),
                 (9612, 9502, '2', 'read', NOW(), 2),
                 (9613, 9502, '3', 'read', NOW(), 3),
                 (9621, 9503, '1', 'read', NOW(), 1),
                 (9622, 9503, '2', 'read', NOW(), 2),
                 (9623, 9503, '3', 'read', NOW(), 3),
                 (9631, 9504, '1', 'read', NOW(), 1);
             INSERT INTO thread_manual_credits (thread_id, name, role, \"position\") VALUES
                 (9501, 'Manual Writer', 'writer', 0),
                 (9502, 'Manual Writer', 'writer', 0),
                 (9504, 'Other Person', 'writer', 0);
             INSERT INTO tags (id, name, normalized_name, scope, color, created_at, updated_at) VALUES
                 (9701, 'Moody', 'moody', 'global', '#225588', NOW(), NOW()),
                 (9702, 'Other Tag', 'other tag', 'global', '#225588', NOW(), NOW());
             INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id) VALUES
                 (9701, NOW(), 9601, NULL, NULL),
                 (9701, NOW(), 9621, NULL, NULL),
                 (9701, NOW(), 9622, NULL, NULL),
                 (9701, NOW(), 9623, NULL, NULL),
                 (9702, NOW(), 9631, NULL, NULL);
             INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) VALUES
                 (9801, 'comicvine', 'issue', 'rel-target', '{}'::jsonb, NOW(), NOW()),
                 (9802, 'comicvine', 'issue', 'rel-unrelated', '{\"creator_credits\":[{\"id\":999,\"name\":\"Other Writer\",\"role\":\"writer\"}]}'::jsonb, NOW(), NOW());
             INSERT INTO comicvine_entities (kind, comicvine_id, name) VALUES
                 ('character'::comicvine_entity_kind, 777, 'Target Hero');
             INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, created_at, updated_at) VALUES
                 (9601, 9801, 'confirmed', NOW(), NOW()),
                 (9631, 9802, 'confirmed', NOW(), NOW());
             INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal) VALUES
                 (9801, 'character'::comicvine_entity_kind, 777, NULL, 0);
             INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) VALUES
                 ('rate', '2024-01-01T00:00:00Z', 9502, 9611, 5, 9201),
                 ('rate', '2024-01-02T00:00:00Z', 9502, 9612, 5, 9201),
                 ('rate', '2024-01-03T00:00:00Z', 9502, 9613, 4, 9201),
                 ('rate', '2024-01-04T00:00:00Z', 9503, 9621, 5, 9201),
                 ('rate', '2024-01-05T00:00:00Z', 9503, 9622, 5, 9201),
                 ('rate', '2024-01-06T00:00:00Z', 9503, 9623, 4, 9201),
                 ('rate', '2024-01-07T00:00:00Z', 9504, 9631, 1, 9201);",
        )
        .await
        .expect("seed relevance fixture");
    drop(connection);

    let manual_id = manual_creator_id("Manual Writer").to_string();
    let input = load_creator_affinity_input(&state, 9201, 9601)
        .await
        .expect("load relevance affinity input");
    assert!(input.target_owned);
    // Target features: the manual writer credit and the moody tag.
    let target_keys: Vec<(&str, &str)> = input
        .target_features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    assert!(
        target_keys.contains(&("creator:writer", manual_id.as_str())),
        "target features: {target_keys:?}"
    );
    assert!(target_keys.contains(&("custom", "tag:moody")), "{target_keys:?}");
    assert_eq!(input.history.len(), 7);
    let unrelated = input
        .history
        .iter()
        .find(|row| row.issue_id == "9631")
        .expect("unrelated rated row stays in history");
    assert!(
        unrelated.features.is_empty(),
        "unrelated metadata must not transfer: {:?}",
        unrelated.features
    );
    assert!(!input.tags_by_issue.contains_key(&9631));

    let prediction = input.predict(AffinityConfig::default());
    assert_eq!(prediction.status, AffinityStatus::Ready);
    // Mean over all seven rated rows (5,5,4,5,5,4,1), unrelated included.
    let mean = 29.0 / 7.0;
    assert!((prediction.personal_mean.unwrap() - mean).abs() < 1e-9);
    assert_eq!(prediction.history_rows, 7);
    assert_eq!(prediction.matching_evidence_issues, 6);
    assert_eq!(prediction.known_feature_count, 2);
    // Each matching feature saw ratings (5,5,4): effect (14 - 3*mean)/11.
    let effect = (14.0 - 3.0 * mean) / 11.0;
    let expected = mean + 2.0 * effect;
    assert!(
        (prediction.estimate.unwrap() - expected).abs() < 1e-9,
        "expected {expected}, got {:?}",
        prediction.estimate
    );
    assert_eq!(prediction.contributions.len(), 2);
}

