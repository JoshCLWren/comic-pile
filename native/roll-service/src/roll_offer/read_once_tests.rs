//! #7814: a roll reads the reading order once, under the reader's lock.
use super::session_tests::{post_offer, reader_seed, seeded_state, token};
use crate::router;
use axum::http::StatusCode;
use serde_json::json;

/// Start a roll while another writer holds the reader's lock, let that writer
/// commit `change`, and return the roll's answer. The change is committed only
/// once Postgres reports the roll waiting on the lock, so nothing is timed.
async fn offer_after(change: &str, body: serde_json::Value) -> (StatusCode, serde_json::Value) {
    let (state, _guard) = seeded_state(&reader_seed("offer-lock-reader")).await;
    let url = crate::test_support::database_url().await;
    let (mut writer, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let transaction = writer.transaction().await.unwrap();
    transaction
        .execute("SELECT pg_advisory_xact_lock(1::bigint)", &[])
        .await
        .unwrap();
    transaction.batch_execute(change).await.unwrap();

    let app = router(state);
    let bearer = token("offer-lock-reader", "offer-lock");
    let mut offer = Box::pin(post_offer(&app, &bearer, body));
    let roll_is_waiting = async {
        while !transaction
            .query_one(
                "SELECT EXISTS (SELECT 1 FROM pg_locks
                  WHERE locktype = 'advisory' AND NOT granted
                    AND database = (SELECT oid FROM pg_database
                                     WHERE datname = current_database()))",
                &[],
            )
            .await
            .unwrap()
            .get::<_, bool>(0)
        {}
    };
    tokio::select! {
        early = &mut offer => panic!("the roll must wait for the lock: {early:?}"),
        () = roll_is_waiting => {}
    }
    transaction.commit().await.unwrap();
    offer.await
}

#[tokio::test]
async fn a_series_finished_while_the_roll_waits_is_not_offered() {
    let (status, body) = offer_after(
        "UPDATE threads SET status = 'completed' WHERE user_id = 1",
        json!({ "idempotency_key": "finished-while-waiting" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

/// The blocked series stays active, so its status alone cannot show the change.
#[tokio::test]
async fn a_series_blocked_while_the_roll_waits_is_not_offered() {
    let (status, body) = offer_after(
        "INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
         VALUES (NOW(), 100, 110, '', 'reader')",
        json!({ "idempotency_key": "blocked-while-waiting", "snoozed_thread_ids": [10] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

/// The compact snapshot carries no titles, issue numbers or list names. The
/// offer still names the comic, and a reading loop still names its list.
#[tokio::test]
async fn offers_and_loop_errors_keep_their_names() {
    let (state, _guard) = seeded_state(&reader_seed("offer-names-reader")).await;
    let app = router(state.clone());
    let bearer = token("offer-names-reader", "offer-names");
    let (status, body) = post_offer(
        &app,
        &bearer,
        json!({ "idempotency_key": "named-offer", "snoozed_thread_ids": [10] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["title"], "Monstress");
    assert_eq!(body["issue_id"], 110);
    assert_eq!(body["issue_number"], "1");
    assert_eq!(body["queue_position"], 2);

    let connection = crate::db::checkout(&state).await.unwrap();
    connection
        .batch_execute(
            "INSERT INTO custom_cbl_lists (id, user_id, name, mode, created_at, updated_at)
             SELECT 7814, user_id, 'Crossover Order', 'strict', NOW(), NOW()
             FROM threads WHERE id = 10;
             INSERT INTO custom_cbl_entries (list_id, issue_id, position, created_at)
             VALUES (7814, 110, 1, NOW()), (7814, 100, 2, NOW());
             INSERT INTO dependencies (created_at, source_issue_id, target_issue_id, note, origin)
             VALUES (NOW(), 100, 110, '', 'reader')",
        )
        .await
        .unwrap();
    drop(connection);
    let (status, body) =
        post_offer(&app, &bearer, json!({ "idempotency_key": "loop-offer" })).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let message = body.to_string();
    assert!(
        message.contains("Crossover Order"),
        "the loop names its list: {message}"
    );
}
