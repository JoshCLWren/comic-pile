//! #8357: the affinity read stays within the #7614 database-transfer
//! budget on a 1,000-series fixture, and unrelated unrated library
//! growth does not change its result or its transfer.
//!
//! The parity half runs on the plain disposable test database and
//! asserts hand-computed baseline values (personal mean and history
//! rows include every rated row; only the ten series sharing the
//! target writer/character contribute matching evidence). The budget
//! half measures actual wire bytes on the counting pool (plain
//! disposable test database, no TLS server needed), like
//! `tests/db_transfer_budget_8358.rs`: a zero (unmeasured) result
//! fails instead of passing, and the first (cold) request is asserted
//! and reported separately from the warm budget.

use super::*;

const TARGET_ISSUE: i32 = 899_999;

/// Refresh planner statistics after a bulk seed. The DML-only test role
/// cannot ANALYZE tables it does not own (PostgreSQL only warns and skips
/// it), so without this the planner's choice can depend on autovacuum timing
/// and a 3,000-series fixture can be nested-looped far past the request
/// deadline.
async fn analyze_fixture() {
    let (admin, admin_connection) = tokio_postgres::connect(
        &test_support::process_admin_url(),
        tokio_postgres::NoTls,
    )
    .await
    .expect("admin analyze connection");
    tokio::spawn(async move {
        let _ = admin_connection.await;
    });
    admin
        .batch_execute(
            "ANALYZE threads, issues, comicvine_entities, external_identities, \
             issue_external_identity_mappings, comicvine_issue_entities, events, \
             tags, tag_assignments_arc, thread_manual_credits",
        )
        .await
        .expect("analyze thousand-series affinity fixture");
    drop(admin);
}

/// 1,000 rated series. Series 1..=10 share the target's writer and
/// character and carry the shared `moody` tag, rated 5.0; the other
/// 990 cycle 3/4/5 by series number, summing to a personal mean of
/// exactly 4.01 over all 1,000 rated rows. Every rated issue also
/// carries its own unrelated tag, its own writer, and (for series
/// above 10) its own manual credit, none of which may transfer.
async fn seed_thousand_series(conn: &Conn, user_id: i32) {
    conn.batch_execute(&format!(
        r##"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
        SELECT 700000 + n, {user_id}, 'Budget Series ' || n, 0, n, 'active', NOW()
        FROM generate_series(1, 1000) n;
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        SELECT 800000 + n, 700000 + n, '1', 'read', NOW(), 1
        FROM generate_series(1, 1000) n;
        INSERT INTO comicvine_entities (kind, comicvine_id, name)
        SELECT 'person', 1000 + n, 'Writer ' || n FROM generate_series(1, 1000) n;
        INSERT INTO comicvine_entities (kind, comicvine_id, name) VALUES
            ('person', 100, 'Target Writer'),
            ('character', 2001, 'Budget Hero');
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 900000 + n, 'comicvine', 'issue', 'budget-' || n, '{{}}'::json, NOW(), NOW()
        FROM generate_series(1, 1000) n;
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        SELECT 800000 + n, 900000 + n, 'confirmed', 0.9, NOW(), NOW()
        FROM generate_series(1, 1000) n;
        INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT 900000 + n, 'person', CASE WHEN n <= 10 THEN 100 ELSE 1000 + n END, 'writer', 0
        FROM generate_series(1, 1000) n;
        INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT 900000 + n, 'character', 2001, NULL, 1
        FROM generate_series(1, 10) n;
        INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
        SELECT 'rate', NOW() + n * interval '1 minute', 700000 + n, 800000 + n,
               CASE WHEN n <= 10 THEN 5.0 ELSE 3.0 + (n % 3)::double precision END, {user_id}
        FROM generate_series(1, 1000) n;
        INSERT INTO tags (id, name, normalized_name, scope, color, created_at, updated_at)
        SELECT 300000 + n, 'tag-' || n, 'tag-' || n, 'global', '#225588', NOW(), NOW()
        FROM generate_series(1, 1000) n;
        INSERT INTO tags (id, name, normalized_name, scope, color, created_at, updated_at)
        VALUES (400001, 'moody', 'moody', 'global', '#225588', NOW(), NOW());
        INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        SELECT 300000 + n, NOW(), 800000 + n, NULL, NULL FROM generate_series(1, 1000) n;
        INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        SELECT 400001, NOW(), 800000 + n, NULL, NULL FROM generate_series(1, 10) n;
        INSERT INTO thread_manual_credits (thread_id, name, role, "position")
        SELECT 700000 + n, 'Unrelated Manual ' || n, 'writer', 0
        FROM generate_series(11, 1000) n;
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
        VALUES (799999, {user_id}, 'Budget Target', 0, 9999, 'active', NOW());
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (899999, 799999, '1', 'unread', NOW(), 1);
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES (999999, 'comicvine', 'issue', 'budget-target', '{{}}'::json, NOW(), NOW());
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        VALUES (899999, 999999, 'confirmed', 0.9, NOW(), NOW());
        INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        VALUES (999999, 'person', 100, 'writer', 0),
               (999999, 'character', 2001, NULL, 1);
        INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        VALUES (400001, NOW(), 899999, NULL, NULL);
        "##
    ))
    .await
    .expect("seed thousand-series affinity fixture");
    analyze_fixture().await;
}

/// 2,000 additional unread series sharing entities, tags and manual
/// names with the library. Unrated growth is not affinity evidence:
/// the request and its result must not change.
async fn seed_unrated_growth(conn: &Conn, user_id: i32) {
    conn.batch_execute(&format!(
        r##"
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, created_at)
        SELECT 710000 + n, {user_id}, 'Growth Series ' || n, 0, n, 'active', NOW()
        FROM generate_series(1, 2000) n;
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        SELECT 810000 + n, 710000 + n, '1', 'unread', NOW(), 1
        FROM generate_series(1, 2000) n;
        INSERT INTO comicvine_entities (kind, comicvine_id, name)
        SELECT 'person', 5000 + n, 'Growth Writer ' || n FROM generate_series(1, 2000) n;
        INSERT INTO external_identities (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 910000 + n, 'comicvine', 'issue', 'growth-' || n, '{{}}'::json, NOW(), NOW()
        FROM generate_series(1, 2000) n;
        INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, confidence, created_at, updated_at)
        SELECT 810000 + n, 910000 + n, 'confirmed', 0.9, NOW(), NOW()
        FROM generate_series(1, 2000) n;
        INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT 910000 + n, 'person', 5000 + n, 'writer', 0 FROM generate_series(1, 2000) n;
        INSERT INTO comicvine_issue_entities (issue_external_identity_id, kind, comicvine_id, role, ordinal)
        SELECT 910000 + n, 'person', 100, 'writer', 1 FROM generate_series(1, 2000) n;
        INSERT INTO tags (id, name, normalized_name, scope, color, created_at, updated_at)
        SELECT 310000 + n, 'growth-tag-' || n, 'growth-tag-' || n, 'global', '#225588', NOW(), NOW()
        FROM generate_series(1, 2000) n;
        INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        SELECT 310000 + n, NOW(), 810000 + n, NULL, NULL FROM generate_series(1, 2000) n;
        INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
        SELECT 400001, NOW(), 810000 + n, NULL, NULL FROM generate_series(1, 2000) n;
        INSERT INTO thread_manual_credits (thread_id, name, role, "position")
        SELECT 710000 + n, 'Unrelated Manual ' || n, 'writer', 0
        FROM generate_series(1, 2000) n;
        "##
    ))
    .await
    .expect("seed unrated growth fixture");
    analyze_fixture().await;
}

fn assert_budget_baseline(body: &Value) {
    assert_eq!(body["status"], "ready", "{body:?}");
    assert_eq!(body["history_rows"], 1000, "{body:?}");
    approx(body["personal_mean"].as_f64().unwrap(), 4.01);
    assert_eq!(body["matching_evidence_issues"], 10, "{body:?}");
    assert!(body["known_feature_count"].as_i64().unwrap() >= 1, "{body:?}");
    let contributions = body["contributions"].as_array().unwrap();
    assert!(!contributions.is_empty(), "{body:?}");
    for contribution in contributions {
        assert_eq!(contribution["sample_size"], 10, "{contribution:?}");
        approx(contribution["effect"].as_f64().unwrap(), 0.55);
    }
}

#[tokio::test]
async fn thousand_series_affinity_baseline_survives_unrated_growth() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-budget").await;
    let conn = state.pool.get().await.unwrap();
    seed_thousand_series(&conn, user_id).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_budget_baseline(&body);

    let conn = state.pool.get().await.unwrap();
    seed_unrated_growth(&conn, user_id).await;
    drop(conn);
    let (status, grown) = get_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK, "{grown:?}");
    assert_eq!(body, grown, "unrated growth must not change the result");
}

async fn measured_affinity(
    state: &Arc<AppState>,
    token: &str,
    csrf: &str,
    issue_id: i32,
) -> (u64, StatusCode, Value) {
    let ((status, body), bytes) =
        comicpile_roll_service::db::transfer::measure(get_affinity(state, token, csrf, issue_id))
            .await;
    (bytes, status, body)
}

/// Cold+warm budget (#8357, R8): at most 100,000 database wire bytes
/// for the actual HTTP request on the 1,000-series fixture. The pool
/// uses the counting connector (plain disposable test database, no TLS)
/// so it reports real wire bytes; a zero result is unmeasured and fails
/// instead of passing silently. The first request on a fresh pool
/// (cold connection/statement caches) is asserted separately with
/// assert_wire_budget and reported in every failure message; no
/// handshake allowance is applied since the counting connector records
/// actual bytes regardless of TLS.
#[tokio::test]
async fn thousand_series_affinity_within_db_bytes_budget_on_counting_pool() {
    if std::env::var("RUST_ROLL_TEST_DATABASE_URL").is_err() {
        return;
    }
    let url = test_support::database_url().await;
    let config = Config::from_lookup(|key| match key {
        "RUST_ROLL_DATABASE_URL" => Some(url.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-affinity-budget-secret".into()),
        "RUST_ROLL_POOL_SIZE" => Some("1".into()),
        "RUST_ROLL_POOL_TIMEOUT_MS" => Some("10000".into()),
        "RUST_ROLL_REQUEST_TIMEOUT_MS" => Some("30000".into()),
        _ => None,
    })
    .unwrap();
    let state = Arc::new(test_support::db_transfer::counting_app_state(config));
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!(
        "affinity-tls-{}-{}",
        std::process::id(),
        unique_suffix()
    );
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let conn = state.pool.get().await.unwrap();
    seed_thousand_series(&conn, user_id).await;
    drop(conn);

    let (cold, status, body) = measured_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_budget_baseline(&body);
    let (warm, status, warm_body) = measured_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK, "{warm_body:?}");
    let (warm_again, status, _) = measured_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK);
    comicpile_roll_service::test_support::db_transfer::assert_wire_budget(
        "affinity baseline (cold)",
        cold,
    );
    comicpile_roll_service::test_support::db_transfer::assert_wire_budget(
        "affinity baseline (warm)",
        warm,
    );
    assert_eq!(warm, warm_again, "warm reads repeat exactly: cold={cold}");
    eprintln!(
        "#8357 affinity fixture=1000 series: cold={cold} warm={warm} budget=100000"
    );

    let conn = state.pool.get().await.unwrap();
    seed_unrated_growth(&conn, user_id).await;
    drop(conn);
    let (grown, status, grown_body) =
        measured_affinity(&state, &token, &csrf, TARGET_ISSUE).await;
    assert_eq!(status, StatusCode::OK, "{grown_body:?}");
    assert_eq!(body, grown_body, "unrated growth must not change the result");
    test_support::db_transfer::assert_wire_budget("affinity after unrelated growth", grown);
    assert!(
        grown <= warm + 1024,
        "unrated growth inflated transfer: warm={warm} grown={grown} cold={cold}"
    );
}
