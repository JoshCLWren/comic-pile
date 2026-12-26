//! #7924: issue command, source, and idempotency event columns dual-write and backfill.
use super::*;

#[tokio::test]
async fn issue_command_queue_and_reading_session_dual_write_and_backfill() {
    let state = crate::test_support::test_state(2).await.expect("state");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let url = crate::test_support::database_url().await;
    let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("connect");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(
            r#"INSERT INTO users (id, username) VALUES (1, 'roll-reader'), (2, 'other-reader');
               INSERT INTO threads
                   (id, user_id, title, status, issues_remaining,
                    reading_progress, queue_position, queue_position_is_manual,
                    is_blocked, total_issues)
               VALUES
                   (10,1,'Offered run','active',2,'in_progress',1,false,false,2),
                   (20,1,'Second run','active',1,'in_progress',2,false,false,1);
               INSERT INTO issues
                   (id, thread_id, issue_number, status, position, created_at)
               VALUES
                   (101,10,'1','unread',1,now()),
                   (102,10,'2','unread',2,now()),
                   (201,20,'1','unread',1,now());
               UPDATE threads SET next_unread_issue_id = CASE id WHEN 10 THEN 101 WHEN 20 THEN 201 END
                WHERE id IN (10,20);
               INSERT INTO events (user_id,type,rating,die_after) VALUES (1,'rate',4.5,8);
               INSERT INTO events
                   (user_id,type,selected_thread_id,die,result,issue_id,issue_number,context)
               VALUES (1,'roll',10,6,1,101,'1','{}'::json);"#,
        )
        .await
        .expect("seed");

    let user = AuthenticatedUser::for_test(1);
    let rate = roll_offer(Some(4.0), "dual-write-rate-001");
    let tx = client.transaction().await.expect("tx");
    persist(&tx, user, 101, &rate).await.expect("rate issue");
    tx.commit().await.expect("commit rate");

    let unread = IssueReadRateRequest {
        status: Some("unread".into()),
        rating: None,
        issue_number_alias: None,
        idempotency_key: "dual-write-unread-001".into(),
        source: None,
    };
    let tx = client.transaction().await.expect("tx2");
    persist(&tx, user, 101, &unread).await.expect("unread issue");
    tx.commit().await.expect("commit unread");

    let issue_row = client
        .query_one(
            "SELECT issue_command_key, event_source, context->>'issue_command_key', context->>'source'
             FROM events
             WHERE user_id = 1 AND issue_command_key = 'dual-write-rate-001'
             ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("issue row");
    assert_eq!(issue_row.get::<_, Option<String>>(0).as_deref(), Some("dual-write-rate-001"));
    assert_eq!(issue_row.get::<_, Option<String>>(1).as_deref(), Some("roll_offer"));
    assert_eq!(issue_row.get::<_, Option<String>>(2).as_deref(), Some("dual-write-rate-001"));
    assert_eq!(issue_row.get::<_, Option<String>>(3).as_deref(), Some("roll_offer"));

    let shuffle = crate::queue::create_queue_order(
        axum::extract::State(state.clone()),
        user,
        axum::Json(crate::queue::QueueOrderRequest {
            idempotency_key: Some("dual-write-shuffle-001".into()),
        }),
    )
    .await
    .expect("shuffle");
    assert_eq!(shuffle.0, axum::http::StatusCode::CREATED);
    let shuffle_row = client
        .query_one(
            "SELECT idempotency_key, context->>'idempotency_key', context->>'shuffled'
             FROM events WHERE type='shuffle' AND idempotency_key = 'dual-write-shuffle-001'",
            &[],
        )
        .await
        .expect("shuffle row");
    assert_eq!(shuffle_row.get::<_, Option<String>>(0).as_deref(), Some("dual-write-shuffle-001"));
    assert_eq!(shuffle_row.get::<_, Option<String>>(1).as_deref(), Some("dual-write-shuffle-001"));
    assert!(shuffle_row.get::<_, Option<String>>(2).is_some());

    let replay = crate::queue::create_queue_order(
        axum::extract::State(state.clone()),
        user,
        axum::Json(crate::queue::QueueOrderRequest {
            idempotency_key: Some("dual-write-shuffle-001".into()),
        }),
    )
    .await
    .expect("shuffle replay");
    assert_eq!(replay.0, axum::http::StatusCode::OK);
    assert!(replay.1.replayed);

    let tx = client.transaction().await.expect("tx mode");
    let mode = crate::reading_mode::ReadingModeResponse {
        bandwidth: Some("light".into()),
        intent: Some("discover".into()),
        source: Some("roll_offer".into()),
        suggested: false,
    };
    crate::reading_session_write::persist_reading_mode(&tx, user, &mode)
        .await
        .expect("persist mode");
    tx.commit().await.expect("commit mode");
    let mode_row = client
        .query_one(
            "SELECT event_source, context->>'source'
             FROM events WHERE user_id=1 AND type='reading_mode'
             ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("mode row");
    assert_eq!(mode_row.get::<_, Option<String>>(0).as_deref(), Some("roll_offer"));
    assert_eq!(mode_row.get::<_, Option<String>>(1).as_deref(), Some("roll_offer"));

    // Backfill fills pre-existing rows (JSON only).
    client
        .execute(
            "INSERT INTO events (user_id,type,timestamp,context)
             VALUES (1,'issue_command',NOW(),$1::text::json)",
            &[&r#"{"issue_command_key":"backfill-issue-001","source":"direct"}"#],
        )
        .await
        .expect("insert legacy issue event");
    client
        .execute(
            "INSERT INTO events (user_id,type,timestamp,context)
             VALUES (1,'shuffle',NOW(),$1::text::json)",
            &[&r#"{"idempotency_key":"backfill-shuffle-001","shuffled":2}"#],
        )
        .await
        .expect("insert legacy shuffle event");
    client
        .batch_execute(
            "UPDATE public.events SET issue_command_key = context->>'issue_command_key'
             WHERE issue_command_key IS NULL AND context->>'issue_command_key' IS NOT NULL;
             UPDATE public.events SET event_source = context->>'source'
             WHERE event_source IS NULL AND context->>'source' IS NOT NULL;
             UPDATE public.events SET idempotency_key = context->>'idempotency_key'
             WHERE idempotency_key IS NULL AND context->>'idempotency_key' IS NOT NULL;",
        )
        .await
        .expect("backfill");
    let backfilled_issue = client
        .query_one(
            "SELECT issue_command_key, event_source FROM events
             WHERE context->>'issue_command_key'='backfill-issue-001' ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("backfilled issue");
    assert_eq!(backfilled_issue.get::<_, Option<String>>(0).as_deref(), Some("backfill-issue-001"));
    assert_eq!(backfilled_issue.get::<_, Option<String>>(1).as_deref(), Some("direct"));
    let backfilled_shuffle = client
        .query_one(
            "SELECT idempotency_key FROM events
             WHERE context->>'idempotency_key'='backfill-shuffle-001' ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("backfilled shuffle");
    assert_eq!(backfilled_shuffle.get::<_, Option<String>>(0).as_deref(), Some("backfill-shuffle-001"));

    // Shuffle dedup lookup returns identical result through the column for a backfilled row.
    let backfilled_replay = crate::queue::create_queue_order(
        axum::extract::State(state.clone()),
        user,
        axum::Json(crate::queue::QueueOrderRequest {
            idempotency_key: Some("backfill-shuffle-001".into()),
        }),
    )
    .await
    .expect("backfilled shuffle replay");
    assert_eq!(backfilled_replay.0, axum::http::StatusCode::OK);
    assert!(backfilled_replay.1.replayed);

    // Idempotency lookup returns identical result through the column (replay).
    let tx = client.transaction().await.expect("tx replay");
    let replay_issue = persist(
        &tx,
        user,
        101,
        &IssueReadRateRequest {
            status: Some("unread".into()),
            rating: None,
            issue_number_alias: None,
            idempotency_key: "dual-write-unread-001".into(),
            source: None,
        },
    )
    .await
    .expect("idempotent replay");
    assert!(replay_issue.replayed);
    tx.rollback().await.expect("rollback replay");

    // Source filter returns identical result through the column.
    let tx = client.transaction().await.expect("tx pending");
    tx.execute(
        "INSERT INTO events (user_id,type,timestamp,thread_id,issue_id,selected_thread_id,context,event_source)
         VALUES (1,'roll',NOW(),10,101,10,'{}'::json,'roll')",
        &[],
    )
    .await
    .expect("insert offer");
    let pending_before = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .expect("pending before");
    assert_eq!(pending_before, Some((10, Some(101))));
    tx.execute(
        "INSERT INTO events (user_id,type,timestamp,thread_id,issue_id,context,event_source)
         VALUES (1,'rate',NOW(),10,101,$1::text::json,'roll_offer')",
        &[&r#"{"source":"roll_offer"}"#],
    )
    .await
    .expect("insert consuming event");
    let pending_after = crate::reading_session_write::event_pending_offer(&tx, user)
        .await
        .expect("pending after");
    assert_eq!(pending_after, None);
    tx.rollback().await.expect("rollback pending");
}
