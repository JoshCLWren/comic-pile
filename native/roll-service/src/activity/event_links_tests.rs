//! Durable event-link coverage for the Activity page (#7587).

use super::tests::seeded_state;
use crate::{auth::AuthenticatedUser, db};
use tokio_postgres::Client;

async fn link(connection: &Client, id: i32, column: &str) -> Option<i32> {
    connection
        .query_one(&format!("SELECT {column} FROM events WHERE id=$1"), &[&id])
        .await
        .expect("event row")
        .get(0)
}

#[tokio::test]
async fn real_writers_set_links_and_a_deleted_roll_clears_the_snooze_link() {
    use crate::{
        issue_handler::read_rate_issue,
        issue_service::IssueReadRateRequest,
        auth::VerifiedAccessClaims,
        roll_offer::{offer, RollOfferRequest},
    };
    use axum::{extract::Path, extract::State, Json};

    let (state, _db) = seeded_state(
        r#"
        INSERT INTO users (id, username) VALUES (1, 'reader-1');
        INSERT INTO threads
            (id, user_id, title, issues_remaining, status,
             queue_position, total_issues, reading_progress)
        VALUES (10, 1, 'First', 1, 'active', 1, 1, '0%'),
               (20, 1, 'Second', 1, 'active', 2, 1, '0%'),
               (30, 1, 'Third', 1, 'active', 3, 1, '0%');
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        VALUES (100, 10, '1', 'unread', now(), 1),
               (200, 20, '1', 'unread', now(), 1),
               (300, 30, '1', 'unread', now(), 1);
        UPDATE threads t SET next_unread_issue_id = i.id
        FROM issues i WHERE i.thread_id = t.id;
        "#,
    )
    .await;
    let owner = AuthenticatedUser::for_test(1);
    let Json(first) = offer(
        State(state.clone()),
        owner,
        VerifiedAccessClaims::for_test("reader-1", "test-jti", 0),
        Json(RollOfferRequest {
            timezone: None,
            snoozed_thread_ids: vec![],
            idempotency_key: "links-first-offer".into(),
            expected_pending_thread_id: None,
        }),
    )
    .await
    .expect("first roll");
    let Json(second) = offer(
        State(state.clone()),
        owner,
        VerifiedAccessClaims::for_test("reader-1", "test-jti", 0),
        Json(RollOfferRequest {
            timezone: None,
            snoozed_thread_ids: vec![],
            idempotency_key: "links-second-offer".into(),
            expected_pending_thread_id: Some(first.thread_id),
        }),
    )
    .await
    .expect("reroll");
    let connection = db::checkout(&state).await.expect("test connection");
    let offer_roll: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE type='roll' AND user_id=1
               AND context->>'roll_offer_key'='links-second-offer'",
            &[],
        )
        .await
        .expect("offer roll")
        .get(0);
    let snooze_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE type='snooze' AND user_id=1 ORDER BY id DESC LIMIT 1",
            &[],
        )
        .await
        .expect("snooze")
        .get(0);
    assert_eq!(
        link(&connection, snooze_id, "linked_roll_event_id").await,
        Some(offer_roll)
    );

    let issue_id = second.issue_id.expect("rolled issue");
    let Json(receipt) = read_rate_issue(
        State(state.clone()),
        owner,
        crate::auth::VerifiedAccessClaims::for_test("reader-1", "test-jti", 0),
        Path(issue_id),
        Json(IssueReadRateRequest {
            status: Some("read".into()),
            rating: Some(3.0),
            issue_number_alias: None,
            idempotency_key: "links-roll-rating".into(),
            source: Some("roll_offer".into()),
        }),
    )
    .await
    .expect("rate offered comic");
    assert!(receipt.rating_event_created);
    let dice_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'dice_command_key'=$1",
            &[&format!(
                "roll-rating-{}-links-roll-rating",
                second.thread_id
            )],
        )
        .await
        .expect("dice step")
        .get(0);
    let receipt_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'issue_command_key'='links-roll-rating'",
            &[],
        )
        .await
        .expect("rating receipt")
        .get(0);
    assert_eq!(
        link(&connection, receipt_id, "rating_dice_event_id").await,
        Some(dice_id)
    );

    // #8338: a direct rating writes its own dice step through the same
    // durable writer, so its receipt links to the companion exactly like a
    // Roll completion's does.
    let Json(direct) = read_rate_issue(
        State(state.clone()),
        owner,
        crate::auth::VerifiedAccessClaims::for_test("reader-1", "test-jti", 0),
        Path(first.issue_id.expect("snoozed issue")),
        Json(IssueReadRateRequest {
            status: Some("read".into()),
            rating: Some(4.0),
            issue_number_alias: None,
            idempotency_key: "links-direct-rating".into(),
            source: Some("direct".into()),
        }),
    )
    .await
    .expect("direct rating");
    assert!(direct.rating_event_created);
    let direct_dice_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'dice_command_key'=$1",
            &[&format!("roll-rating-{}-links-direct-rating", first.thread_id)],
        )
        .await
        .expect("direct dice step")
        .get(0);
    let direct_id: i32 = connection
        .query_one(
            "SELECT id FROM events WHERE context->>'issue_command_key'='links-direct-rating'",
            &[],
        )
        .await
        .expect("direct receipt")
        .get(0);
    assert_eq!(
        link(&connection, direct_id, "rating_dice_event_id").await,
        Some(direct_dice_id)
    );

    connection
        .execute("DELETE FROM events WHERE id=$1", &[&offer_roll])
        .await
        .expect("delete the linked offer roll");
    assert_eq!(
        link(&connection, snooze_id, "linked_roll_event_id").await,
        None
    );
}
