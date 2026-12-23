#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7503: the scoped affinity loader must predict identically whether it
//! reads credits from the typed ComicVine tables (#7576/#7577) or from the
//! legacy `metadata_json` parse.
//!
//! The typed path elects each issue's confirmed ComicVine identity, reads
//! `comicvine_issue_entities`/`comicvine_entities` through indexed joins and
//! skips the metadata fallback for every issue whose entities came from the
//! typed tables. The fallback is the unchanged pre-#7503 parse, so one fixed
//! fixture loaded through both paths is the acceptance test the issue asks
//! for: same library data in, same predicted value out.
//!
//! Reader identities with numeric ComicVine ids get their typed rows from the
//! production insert-time normalize trigger (`comicvine_normalize`, the same
//! function as the one-time backfill), so the fixture exercises the real
//! backfill shape, not a hand-invented one. Identities with non-numeric ids
//! never populate the typed tables and exercise the fallback.
//!
//! The `comicvine_issue_entities` foreign key to `comicvine_entities` makes
//! an orphan typed row (the LEFT JOIN/COALESCE missing-catalog case) impossible
//! to seed through the schema, so that defensive branch has no runtime
//! fixture here.

use comicpile_roll_service::{
    affinity::{AffinityConfig, AffinityStatus, DEFAULT_ESTIMATE, MAX_RATING, MIN_RATING},
    creators_v2::affinity_loading::load_creator_affinity_input,
    db, test_support,
};
use serde_json::{json, Value};

type Conn = deadpool_postgres::Object;

async fn identity(conn: &Conn, id: i32, external_id: &str, metadata: Value) {
    conn.execute(
        "INSERT INTO external_identities (id, provider, entity_type, external_id, \
         metadata_json, created_at, updated_at) \
         VALUES ($1, 'comicvine', 'issue', $2, $3, NOW(), NOW())",
        &[&id, &external_id, &metadata],
    )
    .await
    .expect("insert identity");
}

async fn map_identity(conn: &Conn, issue_id: i32, identity_id: i32) {
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) \
         VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity_id],
    )
    .await
    .expect("map identity");
}

#[allow(clippy::too_many_arguments)]
async fn rate(conn: &Conn, user_id: i32, thread_id: i32, issue_id: i32, at: &str, rating: f64) {
    let at: chrono::DateTime<chrono::Utc> = at.parse().expect("valid fixture timestamp");
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id) \
         VALUES ('rate', $1, $2, $3, $4, $5)",
        &[&at, &thread_id, &issue_id, &rating, &user_id],
    )
    .await
    .expect("rate issue");
}

fn feature_keys(
    features: &[comicpile_roll_service::affinity::AffinityFeature],
) -> Vec<(String, String, String, String)> {
    features
        .iter()
        .map(|feature| {
            (
                feature.namespace.clone(),
                feature.stable_id.clone(),
                feature.display_label.clone(),
                feature.source.clone(),
            )
        })
        .collect()
}

/// One fixed library, two readers: A's identities carry numeric ComicVine ids
/// (typed tables backfilled at insert), B mirrors the same data under
/// non-numeric ids (no typed rows, legacy metadata parse). Every predicted
/// value must match exactly.
#[tokio::test]
async fn typed_entity_path_matches_legacy_metadata_prediction_on_a_fixed_fixture() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.execute(
        "INSERT INTO users (id, username) VALUES (9201, 'affinity-typed-a'), \
         (9202, 'affinity-legacy-b')",
        &[],
    )
    .await
    .expect("seed users");
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, \
         total_issues) \
         VALUES (9401, 9201, 'Typed Series', 0, 1, 'active', 5), \
                (9404, 9201, 'Typed Series Dup', 0, 2, 'active', 1), \
                (9402, 9202, 'Legacy Series', 0, 3, 'active', 5), \
                (9405, 9202, 'Legacy Series Dup', 0, 4, 'active', 1)",
        &[],
    )
    .await
    .expect("seed threads");
    // The target's suppressed duplicate copy lives in its own "Dup" series,
    // mirroring the existing loader fixture (issue numbers are unique per
    // thread; the shared ComicVine identity, not the thread, makes them one
    // logical issue).
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES \
            (9028, 9401, '1', 'read', NOW(), 1), \
            (9029, 9401, '2', 'read', NOW(), 2), \
            (9030, 9401, '3', 'read', NOW(), 3), \
            (9031, 9401, '4', 'read', NOW(), 4), \
            (9032, 9401, '5', 'unread', NOW(), 5), \
            (9033, 9404, '1', 'unread', NOW(), 1), \
            (9128, 9402, '1', 'read', NOW(), 1), \
            (9129, 9402, '2', 'read', NOW(), 2), \
            (9130, 9402, '3', 'read', NOW(), 3), \
            (9131, 9402, '4', 'read', NOW(), 4), \
            (9132, 9402, '5', 'unread', NOW(), 5), \
            (9133, 9405, '1', 'unread', NOW(), 1)",
        &[],
    )
    .await
    .expect("seed issues");

    // The same credit/semantic data under both identity shapes. The numeric
    // ids make the normalize trigger fill the typed tables from this exact
    // metadata; the `cv-` ids leave it untouched.
    let writer_100 = json!({"id": 100, "name": "Writer One", "role": "Writer"});
    let writer_100_lower = json!({"id": 100, "name": "Writer One", "role": "writer"});
    let cover_300 = json!({"id": 300, "name": "Cover Artist", "role": "Cover Artist"});
    let wolverine = json!({"id": 31, "name": "Wolverine"});
    let x_men = json!({"id": 20, "name": "X-Men"});
    let dark_phoenix = json!({"id": 40, "name": "Dark Phoenix Saga"});
    let metadata_1 = json!({"creator_credits": [writer_100], "characters": [wolverine]});
    let metadata_2 = json!({"creator_credits": [writer_100_lower], "teams": [x_men]});
    let metadata_3 = json!({"creator_credits": [writer_100_lower], "story_arcs": [dark_phoenix]});
    let metadata_4 = json!({"creator_credits": []});
    let metadata_5 = json!({
        "creator_credits": [writer_100, cover_300],
        "characters": [wolverine]
    });
    for (id, external_id, metadata) in [
        (9601, "75039028", &metadata_1),
        (9602, "75039029", &metadata_2),
        (9603, "75039030", &metadata_3),
        (9604, "75039031", &metadata_4),
        (9605, "75039032", &metadata_5),
        (9701, "cv-75039028", &metadata_1),
        (9702, "cv-75039029", &metadata_2),
        (9703, "cv-75039030", &metadata_3),
        (9704, "cv-75039031", &metadata_4),
        (9705, "cv-75039032", &metadata_5),
    ] {
        identity(&conn, id, external_id, metadata.clone()).await;
    }
    for (issue_id, identity_id) in [
        (9028, 9601),
        (9029, 9602),
        (9030, 9603),
        (9031, 9604),
        // The target's suppressed duplicate copy shares the target identity.
        (9032, 9605),
        (9033, 9605),
        (9128, 9701),
        (9129, 9702),
        (9130, 9703),
        (9131, 9704),
        (9132, 9705),
        (9133, 9705),
    ] {
        map_identity(&conn, issue_id, identity_id).await;
    }
    for (user_id, thread_id, issue_id, at, rating) in [
        (9201, 9401, 9028, "2023-12-01T00:00:00Z", 1.0),
        (9201, 9401, 9028, "2024-01-01T00:00:00Z", 5.0),
        (9201, 9401, 9029, "2024-01-02T00:00:00Z", 5.0),
        (9201, 9401, 9030, "2024-01-03T00:00:00Z", 4.0),
        (9201, 9401, 9031, "2024-01-04T00:00:00Z", 3.0),
        (9202, 9402, 9128, "2023-12-01T00:00:00Z", 1.0),
        (9202, 9402, 9128, "2024-01-01T00:00:00Z", 5.0),
        (9202, 9402, 9129, "2024-01-02T00:00:00Z", 5.0),
        (9202, 9402, 9130, "2024-01-03T00:00:00Z", 4.0),
        (9202, 9402, 9131, "2024-01-04T00:00:00Z", 3.0),
    ] {
        rate(&conn, user_id, thread_id, issue_id, at, rating).await;
    }
    drop(conn);

    // Reader A resolves through the typed tables; reader B through the legacy
    // metadata parse. Both request the suppressed duplicate copy as target.
    let typed = load_creator_affinity_input(&state, 9201, 9033)
        .await
        .expect("load typed reader affinity input");
    let legacy = load_creator_affinity_input(&state, 9202, 9133)
        .await
        .expect("load legacy reader affinity input");
    assert_eq!(typed.target_issue_id, "9032");
    assert!(typed.target_owned);
    assert_eq!(legacy.target_issue_id, "9132");
    assert!(legacy.target_owned);

    // Same rated history, issue for issue: latest authoritative rating, read
    // state and the exact feature identities (namespace, stable id, label,
    // provenance).
    assert_eq!(typed.history.len(), 4);
    assert_eq!(legacy.history.len(), 4);
    for (typed_row, legacy_row) in typed.history.iter().zip(&legacy.history) {
        assert_eq!(typed_row.rating, legacy_row.rating);
        assert_eq!(typed_row.read_status, legacy_row.read_status);
        assert_eq!(
            feature_keys(&typed_row.features),
            feature_keys(&legacy_row.features),
            "issue {} features differ between the typed and legacy paths",
            typed_row.issue_id
        );
    }

    // The target carries the same creator and semantic features on both
    // paths: writer 100, cover 300, character 31.
    let typed_target: Vec<(&str, &str)> = typed
        .target_features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    let legacy_target: Vec<(&str, &str)> = legacy
        .target_features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    assert_eq!(typed_target, legacy_target);
    assert_eq!(
        typed_target,
        vec![
            ("character", "31"),
            ("creator:cover", "300"),
            ("creator:writer", "100")
        ]
    );

    // The acceptance: the whole prediction — estimate, status, evidence and
    // coverage counts, coefficients and contributions — is identical.
    let config = AffinityConfig::default();
    let typed_prediction = typed.predict(config.clone());
    let legacy_prediction = legacy.predict(config);
    assert_eq!(typed_prediction, legacy_prediction);
    // Anchors so a shared regression cannot pass as parity: the fixture
    // reaches Ready with three matching rated issues (writer 100 appears in
    // three history rows).
    assert_eq!(typed_prediction.status, AffinityStatus::Ready);
    assert_eq!(typed_prediction.matching_evidence_issues, 3);
    let estimate = typed_prediction
        .estimate
        .expect("an owned target always estimates");
    assert!(
        estimate >= MIN_RATING && estimate <= MAX_RATING,
        "estimate {estimate} outside the rating range"
    );
}

/// The typed-path scoping guard: an issue whose entities were read from the
/// typed tables must never also run the metadata fallback (no double
/// counting), and an issue with no typed rows must still be read from
/// metadata exactly as before.
#[tokio::test]
async fn hybrid_population_reads_typed_rows_without_double_counting_metadata() {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("seed connection");
    conn.execute(
        "INSERT INTO users (id, username) VALUES (9203, 'affinity-hybrid')",
        &[],
    )
    .await
    .expect("seed user");
    conn.execute(
        "INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, \
         total_issues) \
         VALUES (9403, 9203, 'Hybrid Series', 0, 1, 'active', 3)",
        &[],
    )
    .await
    .expect("seed thread");
    conn.execute(
        "INSERT INTO issues (id, thread_id, issue_number, status, created_at, position) VALUES \
            (9101, 9403, '1', 'read', NOW(), 1), \
            (9102, 9403, '2', 'read', NOW(), 2), \
            (9103, 9403, '3', 'unread', NOW(), 3)",
        &[],
    )
    .await
    .expect("seed issues");
    let writer_100 = json!({"id": 100, "name": "Writer One", "role": "Writer"});
    let penciller_150 = json!({"id": 150, "name": "Pencil Person", "role": "penciller"});
    // Numeric ids: typed rows exist for 9101 and the target 9103.
    identity(
        &conn,
        9801,
        "75039101",
        json!({"creator_credits": [writer_100]}),
    )
    .await;
    identity(
        &conn,
        9803,
        "75039103",
        json!({"creator_credits": [writer_100]}),
    )
    .await;
    // Non-numeric id: 9102 never gets typed rows and stays on the fallback.
    identity(
        &conn,
        9802,
        "cv-75039102",
        json!({"creator_credits": [penciller_150]}),
    )
    .await;
    map_identity(&conn, 9101, 9801).await;
    map_identity(&conn, 9102, 9802).await;
    map_identity(&conn, 9103, 9803).await;
    rate(&conn, 9203, 9403, 9101, "2024-02-01T00:00:00Z", 5.0).await;
    rate(&conn, 9203, 9403, 9102, "2024-02-02T00:00:00Z", 4.0).await;

    // Simulate a partial/inconsistent backfill on 9101's identity: the typed
    // rows no longer carry the metadata's person 100, and carry a person
    // (666) that exists only in the typed tables. A typed-only read yields
    // 666 and never 100; a fallback that also ran would re-add 100 from the
    // metadata and double-count the issue.
    conn.execute(
        "DELETE FROM comicvine_issue_entities \
         WHERE issue_external_identity_id = 9801 AND comicvine_id = 100",
        &[],
    )
    .await
    .expect("drop stale typed row");
    conn.execute(
        "INSERT INTO comicvine_entities (kind, comicvine_id, name) \
         VALUES ('person', 666, 'Typed Only Artist')",
        &[],
    )
    .await
    .expect("seed typed-only entity");
    conn.execute(
        "INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, \
         role) \
         VALUES (9801, 'person', 666, 'inker')",
        &[],
    )
    .await
    .expect("seed typed-only issue entity");
    drop(conn);

    let input = load_creator_affinity_input(&state, 9203, 9103)
        .await
        .expect("load hybrid reader affinity input");
    assert!(input.target_owned);
    assert_eq!(input.history.len(), 2);
    let row_9101 = input
        .history
        .iter()
        .find(|row| row.issue_id == "9101")
        .expect("rated typed issue");
    let keys_9101: Vec<(&str, &str)> = row_9101
        .features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    // Typed path only: the typed-only inker is present, and the metadata's
    // writer 100 is absent because the fallback never re-reads a typed issue.
    assert_eq!(keys_9101, vec![("creator:inker", "666")]);
    let row_9102 = input
        .history
        .iter()
        .find(|row| row.issue_id == "9102")
        .expect("rated legacy issue");
    let keys_9102: Vec<(&str, &str)> = row_9102
        .features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    // Fallback path unchanged for an issue with no typed rows.
    assert_eq!(keys_9102, vec![("creator:penciler", "150")]);
    let target_keys: Vec<(&str, &str)> = input
        .target_features
        .iter()
        .map(|f| (f.namespace.as_str(), f.stable_id.as_str()))
        .collect();
    assert_eq!(target_keys, vec![("creator:writer", "100")]);

    // End-to-end anchor: the history knows no writer 100 feature, so the
    // target's only feature is unknown and the core reports the typed
    // insufficient-evidence state with the explicit default.
    let prediction = input.predict(AffinityConfig::default());
    assert_eq!(prediction.status, AffinityStatus::InsufficientEvidence);
    assert_eq!(prediction.estimate, Some(DEFAULT_ESTIMATE));
}
