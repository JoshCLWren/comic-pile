use super::*;

fn stat(
    creator_key: &str,
    display_name: &str,
    role: &str,
    evidence_count: i32,
    distinct_thread_count: i32,
    mean_rating: f64,
) -> CreditedStat {
    CreditedStat {
        creator_key: creator_key.to_string(),
        display_name: display_name.to_string(),
        role: role.to_string(),
        evidence_count,
        distinct_thread_count,
        mean_rating,
    }
}

#[test]
fn affinity_measures_the_creator_against_the_readers_own_mean() {
    assert!(affinity_for(4.0, 4.0).abs() < f64::EPSILON);
    assert!((affinity_for(5.0, 3.0) - 1.0).abs() < f64::EPSILON);
    assert!((affinity_for(1.0, 3.0) + 1.0).abs() < f64::EPSILON);
    assert!(affinity_for(5.0, 1.0) <= 1.0);
    assert!(affinity_for(1.0, 5.0) >= -1.0);
}

#[test]
fn confidence_reaches_the_gate_at_three_ratings_and_saturates_at_five() {
    assert!(confidence_for(0) < 0.6);
    assert!((confidence_for(3) - 0.6).abs() < f64::EPSILON);
    assert!(confidence_for(5) >= 0.999);
    assert!((confidence_for(9) - 1.0).abs() < f64::EPSILON);
}

#[test]
fn signals_are_role_specific_keys_the_listing_can_dedupe() {
    assert_eq!(signal_key("1234", "writer"), "creator:writer:1234");
    let signals = build_signals(vec![stat("1234", "Ann Nocenti", "writer", 4, 2, 4.5)], 3.0);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].external_key, "creator:writer:1234");
    assert!(signals[0].affinity > 0.0);
    assert!(signals[0].confidence >= 0.6);
}

#[test]
fn a_creator_credited_in_several_roles_is_one_signal_with_most_evidence() {
    let signals = build_signals(
        vec![
            stat("9", "Jack Kirby", "penciler", 2, 2, 5.0),
            stat("9", "Jack Kirby", "writer", 4, 2, 5.0),
        ],
        3.0,
    );
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].external_key, "creator:writer:9");
    assert_eq!(signals[0].evidence_count, 4);
}

#[test]
fn role_ties_fall_to_the_canonical_role_order() {
    let signals = build_signals(
        vec![
            stat("9", "Jack Kirby", "inker", 3, 2, 5.0),
            stat("9", "Jack Kirby", "artist", 3, 2, 5.0),
        ],
        3.0,
    );
    assert_eq!(signals[0].external_key, "creator:artist:9");
}

#[test]
fn non_headline_roles_and_blank_names_are_not_tastes() {
    let signals = build_signals(
        vec![
            stat("1", "Some Editor", "editor", 6, 4, 5.0),
            stat("2", "   ", "writer", 6, 4, 5.0),
            stat("3", "No Evidence", "writer", 0, 0, 5.0),
        ],
        3.0,
    );
    assert!(signals.is_empty());
}

#[test]
fn every_creator_keeps_one_deterministic_row() {
    let signals = build_signals(
        vec![
            stat("2", "Second", "writer", 3, 2, 4.0),
            stat("1", "First", "writer", 3, 2, 4.0),
        ],
        3.0,
    );
    let keys: Vec<&str> = signals
        .iter()
        .map(|signal| signal.external_key.as_str())
        .collect();
    assert_eq!(keys, vec!["creator:writer:1", "creator:writer:2"]);
}

async fn database_fixture() -> (
    std::sync::Arc<crate::AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (7101, 'taste-inference'), (7102, 'taste-inference-other');
             INSERT INTO threads (id, title, format, issues_remaining, queue_position, status, user_id, created_at)
             VALUES (7201, 'Saga', 'Comic', 2, 0, 'active', 7101, NOW()),
                    (7202, 'Y: The Last Man', 'Comic', 2, 1, 'active', 7101, NOW());
             INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
             VALUES (7301, 7201, '1', 'read', NOW(), 0),
                    (7302, 7201, '2', 'read', NOW(), 1),
                    (7303, 7202, '1', 'read', NOW(), 0),
                    (7304, 7202, '2', 'read', NOW(), 1);
             INSERT INTO external_identities
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (7401, 'comicvine', 'issue', 'cv-taste-1',
                     json_build_object('creator_credits', json_build_array(
                         json_build_object('id', 555, 'name', 'Brian K. Vaughan',
                                           'role', json_build_array('writer'))))::json, NOW(), NOW()),
                    (7402, 'comicvine', 'issue', 'cv-taste-2',
                     json_build_object('creator_credits', json_build_array(
                         json_build_object('id', 555, 'name', 'Brian K. Vaughan',
                                           'role', json_build_array('writer'))))::json, NOW(), NOW()),
                    (7403, 'comicvine', 'issue', 'cv-taste-3',
                     json_build_object('creator_credits', json_build_array(
                         json_build_object('id', 555, 'name', 'Brian K. Vaughan',
                                           'role', json_build_array('writer'))))::json, NOW(), NOW()),
                    (7404, 'comicvine', 'issue', 'cv-taste-4',
                     json_build_object('creator_credits', json_build_array(
                         json_build_object('id', 556, 'name', 'Fiona Staples',
                                           'role', json_build_array('artist'))))::json, NOW(), NOW());
             INSERT INTO issue_external_identity_mappings
                 (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
             VALUES (7301, 7401, 'confirmed', 'test', '{}'::json, NOW(), NOW()),
                    (7302, 7402, 'confirmed', 'test', '{}'::json, NOW(), NOW()),
                    (7303, 7403, 'confirmed', 'test', '{}'::json, NOW(), NOW()),
                    (7304, 7404, 'confirmed', 'test', '{}'::json, NOW(), NOW());
             INSERT INTO events (type, timestamp, rating, issue_id, thread_id, user_id)
             VALUES ('rate', NOW() - interval '5 days', 5, 7301, 7201, 7101),
                    ('rate', NOW() - interval '4 days', 5, 7302, 7201, 7101),
                    ('rate', NOW() - interval '3 days', 4, 7303, 7202, 7101),
                    ('rate', NOW() - interval '2 days', 2, 7304, 7202, 7101);",
        )
        .await
        .expect("seed taste inference fixture");
    drop(connection);
    (state, guard)
}

#[tokio::test]
async fn recompute_writes_a_ranked_creator_signal_for_rated_library() {
    use crate::auth::VerifiedAccessClaims;
    use crate::db;
    use crate::taste_discoveries::v2::list_taste_discoveries_v2;
    use axum::extract::{RawQuery, State};
    use axum::Json;
    let (state, _guard) = database_fixture().await;
    let Json(listing) = list_taste_discoveries_v2(
        State(state.clone()),
        RawQuery(None),
        VerifiedAccessClaims::for_test("taste-inference", "jti-7101", 0),
    )
    .await
    .expect("list inferred discoveries");
    assert_eq!(listing.discoveries.len(), 1, "{:?}", listing.discoveries);
    assert_eq!(listing.discoveries[0].external_key, "creator:writer:555");
    assert_eq!(listing.discoveries[0].display_name, "Brian K. Vaughan");
    assert_eq!(listing.discoveries[0].distinct_thread_count, 2);
    assert_eq!(listing.discoveries[0].evidence_count, 3);

    let connection = db::checkout(&state).await.expect("verify connection");
    let stored = connection
        .query_one(
            "SELECT affinity_estimate, confidence FROM taste_signals \
             WHERE user_id = 7101 AND external_key = 'creator:writer:555'",
            &[],
        )
        .await
        .expect("derived signal row");
    let affinity: f64 = stored.get(0);
    let confidence: f64 = stored.get(1);
    drop(connection);
    assert!(affinity > 0.0, "above-baseline creator stays positive");
    assert!(confidence >= 0.6, "three ratings meet the confidence gate");
}

#[tokio::test]
async fn recompute_preserves_reader_verdicts_and_other_readers() {
    use crate::db;
    let (state, _guard) = database_fixture().await;
    let connection = db::checkout(&state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO taste_signals (id, user_id, signal_type, external_key, display_name,
                 affinity_estimate, evidence_count, distinct_thread_count, confidence,
                 user_verdict, verdict_at, created_at, updated_at)
             VALUES (7501, 7101, 'creator', 'creator:writer:555', 'Brian K. Vaughan', 0.1, 1, 1, 0.2,
                     'rejected', NOW(), NOW(), NOW()),
                    (7502, 7102, 'creator', 'creator:writer:555', 'Brian K. Vaughan', 0.9, 5, 3, 0.9,
                     NULL, NULL, NOW(), NOW());",
        )
        .await
        .expect("seed verdict rows");
    recompute(&connection, 7101).await.expect("recompute");
    recompute(&connection, 7102).await.expect("recompute other");
    let verdict_row = connection
        .query_one(
            "SELECT user_verdict, evidence_count FROM taste_signals WHERE id = 7501",
            &[],
        )
        .await
        .expect("verdict row");
    let other_row = connection
        .query_one(
            "SELECT evidence_count, affinity_estimate FROM taste_signals WHERE id = 7502",
            &[],
        )
        .await
        .expect("other reader row");
    drop(connection);
    assert_eq!(
        verdict_row.get::<_, Option<String>>(0).as_deref(),
        Some("rejected"),
        "an explicit reader verdict is authoritative"
    );
    assert_eq!(
        verdict_row.get::<_, i32>(1),
        1,
        "verdict rows are not rewritten"
    );
    assert_eq!(other_row.get::<_, i32>(0), 5, "another reader is untouched");
    assert!((other_row.get::<_, f64>(1) - 0.9).abs() < f64::EPSILON);
}
