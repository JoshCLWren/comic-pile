
use super::unsnooze::UnsnoozeRequest;
use super::*;
use crate::{config::Config, roll_offer::write::OFFER_EVENT_INSERT, router};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::json;
use tower::ServiceExt;

#[test]
fn stale_queue_snooze_cannot_target_a_different_pending_offer() {
    assert!(require_expected_pending(None, None).is_ok());
    assert!(require_expected_pending(None, Some(7)).is_ok());
    assert!(require_expected_pending(Some(7), Some(7)).is_ok());
    assert_eq!(
        require_expected_pending(Some(7), Some(8))
            .unwrap_err()
            .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        require_expected_pending(Some(7), None)
            .unwrap_err()
            .status(),
        StatusCode::CONFLICT
    );
}

#[test]
fn rejects_unbounded_or_malformed_idempotency_keys() {
    assert!(validate_key("roll-offer-0123456789").is_ok());
    assert!(validate_key("short").is_err());
    assert!(validate_key(&"a".repeat(MAX_OFFER_KEY + 1)).is_err());
    assert!(validate_key("roll offer key").is_err());
    assert!(validate_key("roll/offer").is_err());
}

fn frontier(thread_id: i32) -> crate::reading_constraints::EligibleFrontier {
    crate::reading_constraints::EligibleFrontier {
        thread_id,
        issue_id: thread_id * 100,
        queue_position: thread_id,
    }
}

fn ids(pool: &[crate::reading_constraints::EligibleFrontier]) -> Vec<i32> {
    pool.iter().map(|candidate| candidate.thread_id).collect()
}

#[test]
fn exhaustion_is_distinct_from_having_no_eligible_comics() {
    assert!(empty_pool(true)
        .detail()
        .starts_with("No other comics can be rolled right now."));
    assert!(empty_pool(false)
        .detail()
        .starts_with("No comics can be rolled right now."));
}

#[test]
fn snoozes_replenish_from_deeper_eligible_ranks() {
    let candidates: Vec<_> = (1..=4).map(frontier).collect();
    let excluded = HashSet::from([2, 3]);
    let pool = offer_frontiers(&candidates, &excluded, 2);
    // Ranks 2 and 3 are excluded before the d2 limit.
    assert_eq!(ids(&pool), vec![1, 4]);

    let excluded = HashSet::from([3]);
    let pool = offer_frontiers(&candidates, &excluded, 4);
    assert_eq!(ids(&pool), vec![1, 2, 4]);

    assert!(offer_frontiers(&[], &HashSet::new(), 6).is_empty());
}

#[test]
fn cookie_exclusions_are_bounded_and_restore_when_cleared() {
    let eligible = HashSet::from([1, 2, 3]);
    let snoozed = cookie_exclusions(&[2, 9], &eligible);
    assert_eq!(snoozed, HashSet::from([2]));
    assert!(cookie_exclusions(&[], &eligible).is_empty());

    let candidates: Vec<_> = (1..=3).map(frontier).collect();
    let pool = offer_frontiers(&candidates, &snoozed, 3);
    assert_eq!(ids(&pool), vec![1, 3]);

    let cleared = cookie_exclusions(&[], &eligible);
    let pool = offer_frontiers(&candidates, &cleared, 3);
    assert_eq!(
        ids(&pool),
        vec![1, 2, 3],
        "clearing the midnight cookie restores the candidate"
    );
}

#[test]
fn unsnooze_request_shape_requires_explicit_thread_id_and_rejects_unknown_fields() {
    assert!(serde_json::from_str::<UnsnoozeRequest>(r#"{"thread_id": 42}"#).is_ok());
    assert!(
        serde_json::from_str::<UnsnoozeRequest>(r#"{"thread_id": 42, "user_id": 9}"#).is_err()
    );
    assert!(serde_json::from_str::<UnsnoozeRequest>(r#"{}"#).is_err());
}

#[test]
fn request_shape_requires_an_explicit_key_and_rejects_unknown_fields() {
    assert!(serde_json::from_str::<RollOfferRequest>(
        r#"{"idempotency_key":"roll-offer-0123456789","snoozed_thread_ids":[4,8]}"#
    )
    .is_ok());
    assert!(serde_json::from_str::<RollOfferRequest>(
        r#"{"idempotency_key":"roll-offer-0123456789","user_id":9}"#
    )
    .is_err());
    assert!(serde_json::from_str::<RollOfferRequest>(r#"{}"#).is_err());
}

#[tokio::test]
async fn offer_requires_authentication_before_database_access() {
    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let app = router(Arc::new(AppState::new(config).unwrap()));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/offer")
                .header("content-type", "application/json")
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(r#"{"idempotency_key":"roll-offer-0123456789"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

/// Reset the canonical Alembic schema, seed `statements`, and hold the lock.
async fn seeded(
    url: &str,
    statements: &str,
) -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let guard = crate::test_support::reset_for_test(&state).await;
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(statements)
        .await
        .expect("seed canonical schema");
    (client, guard)
}

#[tokio::test]
async fn stored_offer_lookup_and_metadata_are_owner_scoped() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1'), (2, 'reader-2');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status,
                  queue_position, total_issues, reading_progress)
             VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);
             UPDATE threads SET next_unread_issue_id = 100 WHERE id = 10;
             INSERT INTO events
                 (user_id, type, selected_thread_id, die, result, issue_id,
                  issue_number, context, roll_offer_key)
             VALUES (1, 'roll', 10, 6, 2, 100, '1',
                     '{"roll_offer_key":"roll-offer-abc","snoozed_thread_id":7}'::json,
                     'roll-offer-abc');"#,
    )
    .await;
    let owner = AuthenticatedUser::for_test(1);
    let other = AuthenticatedUser::for_test(2);

    let stored = existing_offer(&client, owner, "roll-offer-abc")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.thread_id, 10);
    assert_eq!(stored.die, 6);
    assert_eq!(stored.result, 2);
    assert_eq!(stored.issue_id, Some(100));
    assert_eq!(stored.issue_number.as_deref(), Some("1"));
    assert_eq!(stored.snoozed_thread_id, Some(7));
    // An event written before the face sequence existed reconstructs the
    // immediate direct landing from its stored result.
    assert_eq!(stored.sequence.landings, vec![2]);
    assert_eq!(stored.sequence.resolving_face, 2);
    assert_eq!(stored.sequence.direct_face, 2);
    assert!(existing_offer(&client, other, "roll-offer-abc")
        .await
        .unwrap()
        .is_none());

    let metadata = offer_metadata(&client, owner, 10, Vec::new())
        .await
        .unwrap();
    assert_eq!(metadata.thread_id, 10);
    assert_eq!(metadata.title, "Saga");
    assert!(offer_metadata(&client, other, 10, Vec::new())
        .await
        .is_err());
}

#[tokio::test]
async fn offer_metadata_uses_canonical_display_position() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'Late', 0, 'active', 30),
                    (11, 1, 'Early', 0, 'active', 10),
                    (12, 1, 'Middle', 0, 'active', 20);"#,
    )
    .await;
    let owner = AuthenticatedUser::for_test(1);

    // Every thread is an evaluated candidate, so the canonical ranking is
    // purely queue_position: Early -> 1, Middle -> 2, Late -> 3. The old
    // code forwarded the raw stored positions (10/20/30) instead.
    let late = offer_metadata(&client, owner, 10, vec![10, 11, 12])
        .await
        .unwrap();
    assert_eq!(late.queue_position, 3);
    let middle = offer_metadata(&client, owner, 12, vec![10, 11, 12])
        .await
        .unwrap();
    assert_eq!(middle.queue_position, 2);
    let early = offer_metadata(&client, owner, 11, vec![10, 11, 12])
        .await
        .unwrap();
    assert_eq!(early.queue_position, 1);
}

#[tokio::test]
async fn offer_event_insert_binds_text_json_context() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);"#,
    )
    .await;
    let context = json!({
        "roll_offer_key": "roll-offer-0123456789",
        "snoozed_thread_id": null,
        "face_landings": [6, 2],
        "resolving_face": 2,
        "direct_face": 2,
    })
    .to_string();

    // This is the production binding: a Rust String for a text parameter
    // cast server-side by `$7::text::json`. The old direct JSON cast
    // rejected the String and caused a 500.
    // #3230: the event insert carries no session linkage.
    // #8275: typed columns carry the remaining context keys.
    let row = client
        .query_one(
            OFFER_EVENT_INSERT,
            &[
                &1i32,
                &10i32,
                &6i32,
                &1i32,
                &100i32,
                &Some("1".to_string()),
                &context,
                &"roll-offer-0123456789",
                &Option::<i32>::None,
                &vec![6i32, 2i32],
                &2i32,
                &2i32,
            ],
        )
        .await
        .unwrap();
    assert!(row.get::<_, i32>(0) > 0);
}

/// #8275: legacy-only context rows (pre-typed-columns) must produce the same
/// offer/explanation output as rows with typed columns populated.
#[tokio::test]
async fn legacy_context_offer_replay_matches_typed_columns() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);
    let key = "roll-offer-legacy-typed-parity";

    // Legacy row: only JSON context, typed columns NULL (pre-migration shape).
    let legacy_context = serde_json::json!({
        "roll_offer_key": key,
        "snoozed_thread_id": 77,
        "face_landings": [6, 2],
        "resolving_face": 2,
        "direct_face": 2,
    })
    .to_string();
    client
        .execute(
            "INSERT INTO events
                (type, user_id, selected_thread_id, die, result, issue_id, issue_number, selection_method, context, timestamp, roll_offer_key)
             VALUES ('roll', $1, $2, 6, 2, $3, $4, 'rust_uniform', $5::text::json, now(), $6)",
            &[
                &1i32,
                &10i32,
                &100i32,
                &Some("1".to_string()),
                &legacy_context,
                &key,
            ],
        )
        .await
        .unwrap();

    let legacy = write::existing_offer(&client, user, key)
        .await
        .unwrap()
        .expect("legacy row should replay");
    assert_eq!(legacy.thread_id, 10);
    assert_eq!(legacy.die, 6);
    assert_eq!(legacy.result, 2);
    assert_eq!(legacy.issue_id, Some(100));
    assert_eq!(legacy.issue_number.as_deref(), Some("1"));
    assert_eq!(legacy.snoozed_thread_id, Some(77));
    assert_eq!(legacy.sequence.landings, vec![6, 2]);
    assert_eq!(legacy.sequence.resolving_face, 2);
    assert_eq!(legacy.sequence.direct_face, 2);

    // Typed row: same logical event, typed columns populated.
    let typed_key = "roll-offer-typed-8275-parity";
    let typed_context = serde_json::json!({
        "roll_offer_key": typed_key,
        "snoozed_thread_id": 77,
        "face_landings": [6, 2],
        "resolving_face": 2,
        "direct_face": 2,
    })
    .to_string();
    client
        .execute(
            "INSERT INTO events
                (type, user_id, selected_thread_id, die, result, issue_id, issue_number, selection_method, context, timestamp, roll_offer_key,
                 snoozed_thread_id, face_landings, resolving_face, direct_face)
             VALUES ('roll', $1, $2, 6, 2, $3, $4, 'rust_uniform', $5::text::json, now(), $6, $7, $8, $9, $10)",
            &[
                &1i32,
                &10i32,
                &100i32,
                &Some("1".to_string()),
                &typed_context,
                &typed_key,
                &77i32,
                &vec![6i32, 2i32],
                &2i32,
                &2i32,
            ],
        )
        .await
        .unwrap();

    let typed = write::existing_offer(&client, user, typed_key)
        .await
        .unwrap()
        .expect("typed row should replay");
    assert_eq!(typed.thread_id, legacy.thread_id);
    assert_eq!(typed.die, legacy.die);
    assert_eq!(typed.result, legacy.result);
    assert_eq!(typed.issue_id, legacy.issue_id);
    assert_eq!(typed.issue_number, legacy.issue_number);
    assert_eq!(typed.snoozed_thread_id, legacy.snoozed_thread_id);
    assert_eq!(typed.sequence.landings, legacy.sequence.landings);
    assert_eq!(typed.sequence.resolving_face, legacy.sequence.resolving_face);
    assert_eq!(typed.sequence.direct_face, legacy.sequence.direct_face);
}

/// #3230: the offer event is the single durable record and carries the
/// pending selection for event-derived readers.
#[tokio::test]
async fn persist_offer_writes_the_event_that_carries_pending_offer() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (mut client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'First', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (100, 10, '1', 'unread', now(), 1);"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);
    let sequence = OfferSequence {
        landings: vec![6, 2],
        resolving_face: 2,
        direct_face: 2,
    };

    let tx = client.transaction().await.unwrap();
    let event_id = persist_offer(
        &tx,
        user,
        OfferWrite {
            thread_id: 10,
            issue_id: 100,
            issue_number: Some("1".to_string()),
            die: 8,
            result: 2,
            idempotency_key: "test-offer-write-001",
            snoozed_thread_id: Some(9),
            sequence: &sequence,
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let event = client
        .query_one(
            "SELECT type,user_id,selected_thread_id,die,result,
                    issue_id,issue_number,context->>'roll_offer_key',
                    context->>'snoozed_thread_id',context->'face_landings',
                    context->>'resolving_face',context->>'direct_face',roll_offer_key
             FROM events WHERE id=$1",
            &[&event_id],
        )
        .await
        .unwrap();
    assert_eq!(event.get::<_, String>(0), "roll");
    assert_eq!(event.get::<_, i32>(1), 1);
    assert_eq!(event.get::<_, i32>(2), 10);
    assert_eq!(event.get::<_, i32>(3), 8);
    assert_eq!(event.get::<_, i32>(4), 2);
    assert_eq!(event.get::<_, i32>(5), 100);
    assert_eq!(event.get::<_, String>(6), "1");
    assert_eq!(event.get::<_, String>(7), "test-offer-write-001");
    assert_eq!(event.get::<_, String>(8), "9");
    assert_eq!(event.get::<_, serde_json::Value>(9), json!([6, 2]));
    assert_eq!(event.get::<_, String>(10), "2");
    assert_eq!(event.get::<_, String>(11), "2");
    assert_eq!(event.get::<_, String>(12), "test-offer-write-001");

    // The event itself carries the pending offer for event-derived readers.
    let tx = client.transaction().await.unwrap();
    let derived = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(derived, Some((10, Some(100))));

    let stored = existing_offer(&client, user, "test-offer-write-001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.thread_id, 10);
    assert_eq!(stored.die, 8);
    assert_eq!(stored.result, 2);
    assert_eq!(stored.snoozed_thread_id, Some(9));
    assert_eq!(stored.sequence, sequence);

    // Regression from the retired v1 snooze route tests (#283): the offer
    // writes exactly one roll event, for the replacement, never a phantom
    // roll for the snoozed thread.
    let rolls = client
        .query_one(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE selected_thread_id=9) FROM events",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rolls.get::<_, i64>(0), 1);
    assert_eq!(rolls.get::<_, i64>(1), 0);
}

#[tokio::test]
async fn stale_authenticated_queue_offer_returns_conflict_without_mutation() {
    let _admin = crate::test_support::required_test_admin_url();
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let url = crate::test_support::database_url().await;
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(
            r#"INSERT INTO users (id, username) VALUES (1, 'route-reader');
             INSERT INTO threads
                 (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (8, 1, 'Eight', 1, 'active', 1);
             INSERT INTO issues
                 (id, thread_id, issue_number, status, created_at, position)
             VALUES (80, 8, '1', 'unread', now(), 1);"#,
        )
        .await
        .expect("seed canonical schema");
    // No offer event exists, so the stale expected id conflicts against the
    // event-derived pending offer.

    let app = router(state);
    let token = jsonwebtoken::encode(
        &jsonwebtoken::Header::default(),
        &json!({
            "sub": "route-reader",
            "type": "access",
            "jti": "stale-offer-route-token",
        }),
        &jsonwebtoken::EncodingKey::from_secret(
            crate::test_support::TEST_JWT_SECRET.as_bytes(),
        )
        .unwrap(),
    )
    .unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v2/roll/offer")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {token}"))
                .header("cookie", "csrf_token=synthetic-test-csrf")
                .header("x-csrf-token", "synthetic-test-csrf")
                .body(Body::from(
                    r#"{"idempotency_key":"roll-offer-stale-012345","expected_pending_thread_id":7}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);

    let events: i64 = client
        .query_one("SELECT count(*) FROM events WHERE user_id = 1", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(events, 0);
}
