use super::*;
use crate::{config::Config, outbound::RecordingFakeOutbound, test_support::DB_LOCK};
use axum::http::{HeaderMap, StatusCode};
use bytes::Bytes;
use serde_json::json;

fn outbound_with(bodies: &[Value]) -> Arc<RecordingFakeOutbound> {
    let fake = Arc::new(RecordingFakeOutbound::new());
    for body in bodies {
        fake.push_ok(StatusCode::OK, HeaderMap::new(), Bytes::from(body.to_string()));
    }
    fake
}

fn test_state(fake: &Arc<RecordingFakeOutbound>) -> Arc<AppState> {
    let database = tokio::runtime::Handle::current().block_on(async {
        crate::test_support::database_url().await
    });
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-metron-backfill-test".into()),
        _ => None,
    })
    .expect("backfill test config");
    Arc::new(AppState::with_outbound(config, fake.clone()).expect("backfill test state"))
}

async fn seed_one_issue(state: &Arc<AppState>) {
    let connection = crate::db::checkout(state).await.expect("seed connection");
    connection
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (780701, 'metron-backfill-owner');
             INSERT INTO threads
               (id, user_id, title, issues_remaining, queue_position, status,
                total_issues, reading_progress)
             VALUES (780702, 780701, 'Saga', 1, 1, 'active', 1, 'in_progress');
             INSERT INTO issues
               (id, thread_id, issue_number, status, created_at, position)
             VALUES (780703, 780702, '1', 'unread', NOW(), 1);
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (780704, 'comicvine', 'issue', '4000-12345',
                     '{\"name\":\"Saga #1\"}'::json, NOW(), NOW());
             INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES (780703, 780704, 'confirmed', NOW(), NOW());",
        )
        .await
        .expect("seed issue");
}

async fn seed_second_issue(state: &Arc<AppState>) {
    let connection = crate::db::checkout(state).await.expect("seed2 connection");
    connection
        .batch_execute(
            "INSERT INTO issues
               (id, thread_id, issue_number, status, created_at, position)
             VALUES (780705, 780702, '2', 'unread', NOW(), 2);
             INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (780706, 'comicvine', 'issue', '4000-99999',
                     '{\"name\":\"Saga #2\"}'::json, NOW(), NOW());
             INSERT INTO issue_external_identity_mappings
               (issue_id, external_identity_id, status, created_at, updated_at)
             VALUES (780705, 780706, 'confirmed', NOW(), NOW());",
        )
        .await
        .expect("seed issue 2");
}

#[tokio::test]
async fn fills_facts_and_resumes_without_repeating_finished() {
    let _guard = DB_LOCK.lock().await;
    let fake = outbound_with(&[
        // issue 1: lookup by cv_id then detail
        json!({"count": 1, "results": [{"id": 5001, "cv_id": 12345}]}),
        json!({
            "id": 5001,
            "price": "3.99",
            "page": 32,
            "upc": "012345678901",
            "sku": "JAN240001",
            "foc_date": "2024-01-01",
            "store_date": "2024-01-10",
            "gcd_id": 9876,
            "variants": [{"id": 9001}, {"id": 9002}],
            "reprints": [{"id": 9100}]
        }),
        // issue 2: lookup miss
        json!({"count": 0, "results": []}),
    ]);
    let database = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-metron-backfill-test".into()),
        _ => None,
    })
    .expect("backfill test config");
    let state = Arc::new(AppState::with_outbound(config, fake.clone()).expect("state"));
    crate::test_support::reset(&state).await;
    seed_one_issue(&state).await;
    seed_second_issue(&state).await;

    let report = run(
        &state,
        Some("TESTKEY"),
        BackfillBudget { max_identities: 10, max_requests: 10 },
        None,
    )
    .await
    .expect("run");
    assert_eq!(report.checked, 2);
    assert_eq!(report.filled, 1);
    assert_eq!(report.missing, 1);
    assert_eq!(report.failed, 0);
    assert!(!report.rate_limited);
    assert_eq!(report.requests_made, 3); // 2 for match (lookup+detail) + 1 for miss

    let connection = crate::db::checkout(&state).await.expect("check connection");
    let fact = connection
        .query_one(
            "SELECT metron_issue_key, price::text, page_count, upc, sku,
                    order_cutoff_date::text, store_date::text, gcd_issue_key
             FROM metron_issue_facts WHERE external_identity_id = 780704",
            &[],
        )
        .await
        .expect("fact row");
    assert_eq!(fact.get::<_, i64>(0), 5001);
    assert_eq!(fact.get::<_, Option<String>>(1).as_deref(), Some("3.99"));
    assert_eq!(fact.get::<_, Option<i32>>(2), Some(32));
    assert_eq!(fact.get::<_, Option<String>>(3).as_deref(), Some("012345678901"));
    assert_eq!(fact.get::<_, Option<String>>(4).as_deref(), Some("JAN240001"));
    assert_eq!(fact.get::<_, Option<String>>(5).as_deref(), Some("2024-01-01"));
    assert_eq!(fact.get::<_, Option<String>>(6).as_deref(), Some("2024-01-10"));
    assert_eq!(fact.get::<_, Option<String>>(7).as_deref(), Some("9876"));

    let variants: Vec<i64> = connection
        .query(
            "SELECT variant_metron_issue_id FROM metron_issue_variants
             WHERE external_identity_id = 780704 ORDER BY variant_metron_issue_id",
            &[],
        )
        .await
        .expect("variants")
        .into_iter()
        .map(|r| r.get::<_, i64>(0))
        .collect();
    assert_eq!(variants, vec![9001, 9002]);
    let reprints: Vec<i64> = connection
        .query(
            "SELECT reprint_metron_issue_id FROM metron_issue_reprints
             WHERE external_identity_id = 780704 ORDER BY reprint_metron_issue_id",
            &[],
        )
        .await
        .expect("reprints")
        .into_iter()
        .map(|r| r.get::<_, i64>(0))
        .collect();
    assert_eq!(reprints, vec![9100]);

    let states: Vec<(String, Option<i64>)> = connection
        .query(
            "SELECT match_state, metron_issue_key FROM metron_issue_backfill_state
             WHERE external_identity_id IN (780704, 780706) ORDER BY external_identity_id",
            &[],
        )
        .await
        .expect("states")
        .into_iter()
        .map(|r| (r.get::<_, String>(0), r.get::<_, Option<i64>>(1)))
        .collect();
    assert_eq!(
        states,
        vec![("matched".to_string(), Some(5001)), ("none".to_string(), None)]
    );
    drop(connection);

    // Resume: no more HTTP calls, finished comics are not repeated.
    let calls_before = fake.calls().len();
    let report2 = run(
        &state,
        Some("TESTKEY"),
        BackfillBudget { max_identities: 10, max_requests: 10 },
        None,
    )
    .await
    .expect("run2");
    assert_eq!(report2.checked, 0);
    assert_eq!(report2.filled, 0);
    assert_eq!(report2.missing, 0);
    assert_eq!(fake.calls().len(), calls_before);
}

#[tokio::test]
async fn stops_when_request_budget_is_exhausted() {
    let _guard = DB_LOCK.lock().await;
    let fake = outbound_with(&[
        // only first lookup will be allowed (budget=1)
        json!({"count": 1, "results": [{"id": 5001, "cv_id": 12345}]}),
        // detail would be needed but budget is exhausted
        json!({
            "id": 5001, "price": "1.00", "page": 20, "gcd_id": 1
        }),
    ]);
    let database = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-metron-backfill-test".into()),
        _ => None,
    })
    .expect("config");
    let state = Arc::new(AppState::with_outbound(config, fake.clone()).expect("state"));
    crate::test_support::reset(&state).await;
    seed_one_issue(&state).await;
    seed_second_issue(&state).await;

    // Budget of 1 request: can do lookup for first issue but not its detail.
    let report = run(
        &state,
        Some("TESTKEY"),
        BackfillBudget { max_identities: 10, max_requests: 1 },
        None,
    )
    .await
    .expect("run");
    assert_eq!(report.requests_made, 1);
    // It looked up issue 1 (1 request) then stopped because budget exhausted before detail.
    assert_eq!(report.filled, 0);
    assert_eq!(report.missing, 0);
    // Only 1 HTTP call was actually made.
    assert_eq!(fake.calls().len(), 1);

    // Nothing persisted as finished.
    let connection = crate::db::checkout(&state).await.expect("conn");
    let count: i64 = connection
        .query_one("SELECT count(*) FROM metron_issue_backfill_state", &[])
        .await
        .expect("count")
        .get(0);
    assert_eq!(count, 0);
}

#[tokio::test]
async fn rate_limit_stops_without_recording_miss() {
    let _guard = DB_LOCK.lock().await;
    let fake = Arc::new(RecordingFakeOutbound::new());
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", "120".parse().unwrap());
    fake.push_ok(StatusCode::TOO_MANY_REQUESTS, headers, Bytes::new());
    let database = crate::test_support::database_url().await;
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(database.clone()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-metron-backfill-test".into()),
        _ => None,
    })
    .expect("config");
    let state = Arc::new(AppState::with_outbound(config, fake.clone()).expect("state"));
    crate::test_support::reset(&state).await;
    seed_one_issue(&state).await;

    let report = run(
        &state,
        Some("TESTKEY"),
        BackfillBudget::default(),
        None,
    )
    .await
    .expect("run");
    assert!(report.rate_limited);
    assert_eq!(report.filled, 0);
    assert_eq!(report.missing, 0);

    let connection = crate::db::checkout(&state).await.expect("conn");
    let count: i64 = connection
        .query_one("SELECT count(*) FROM metron_issue_backfill_state", &[])
        .await
        .expect("count")
        .get(0);
    assert_eq!(count, 0);
}
