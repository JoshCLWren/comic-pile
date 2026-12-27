use super::*;

/// A rolling deploy can still write a JSON-only event after backfill. Both
/// representations must replay without crossing reader boundaries.
#[tokio::test]
async fn offer_key_backfill_and_mixed_writer_replay_preserve_values() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let (client, _db) = seeded(
        &url,
        r#"INSERT INTO users (id, username) VALUES (1, 'typed-owner'), (2, 'typed-other');
           INSERT INTO threads (id, user_id, title, issues_remaining, status, queue_position)
             VALUES (10, 1, 'Owner', 0, 'active', 1), (20, 2, 'Other', 0, 'active', 1);
           INSERT INTO events (id, user_id, type, selected_thread_id, die, result, context, timestamp)
             VALUES (8001, 1, 'roll', 10, 6, 1, '{"roll_offer_key":"shared-key"}', '2020-01-01'),
                    (8002, 2, 'roll', 20, 6, 2, '{"roll_offer_key":"shared-key"}', '2020-01-01');
           INSERT INTO events (id, user_id, type, context, timestamp)
             VALUES (8003, 1, 'unsnooze', '{"dice_command_key":"legacy-unsnooze"}', '2020-01-01');
           INSERT INTO events (id, user_id, type, roll_offer_key, context, timestamp)
             VALUES (8005, 1, 'roll', 'keep-typed', '{"roll_offer_key":"legacy-different"}', '2020-01-01');"#,
    )
    .await;
    let user = AuthenticatedUser::for_test(1);
    assert_eq!(
        existing_offer(&client, user, "shared-key")
            .await
            .unwrap()
            .unwrap()
            .thread_id,
        10
    );

    let backfill = include_str!(
        "../../../../migrate/migrations/U1798292515__event_context_backfill_roll_offer.sql"
    );
    client.batch_execute(backfill).await.unwrap();
    client.batch_execute(backfill).await.unwrap();
    let rows = client
        .query(
            "SELECT roll_offer_key, context->>'roll_offer_key' FROM events WHERE id=8001",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(rows[0].get::<_, String>(0), "shared-key");
    assert_eq!(rows[0].get::<_, String>(1), "shared-key");
    let row = client
        .query_one(
            "SELECT dice_command_key, context->>'dice_command_key' FROM events WHERE id=8003",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "legacy-unsnooze");
    assert_eq!(row.get::<_, String>(1), "legacy-unsnooze");
    let preserved: String = client
        .query_one("SELECT roll_offer_key FROM events WHERE id=8005", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(preserved, "keep-typed");

    // A typed-only row proves lookup no longer requires the JSON key. Test
    // data only: real application writers retain both fields.
    client.batch_execute(
        r#"UPDATE events SET context='{}' WHERE id=8001;
           INSERT INTO events (id, user_id, type, selected_thread_id, die, result, context, timestamp)
             VALUES (8004, 1, 'roll', 10, 8, 3, '{"roll_offer_key":"shared-key"}', '2020-01-02');"#,
    ).await.unwrap();
    assert_eq!(
        existing_offer(&client, user, "shared-key")
            .await
            .unwrap()
            .unwrap()
            .die,
        8
    );
    client
        .batch_execute("DELETE FROM events WHERE id=8004")
        .await
        .unwrap();
    assert_eq!(
        existing_offer(&client, user, "shared-key")
            .await
            .unwrap()
            .unwrap()
            .die,
        6
    );
    assert_eq!(
        existing_offer(&client, AuthenticatedUser::for_test(2), "shared-key")
            .await
            .unwrap()
            .unwrap()
            .thread_id,
        20
    );
    client.batch_execute(backfill).await.unwrap();
    let typed: String = client
        .query_one("SELECT roll_offer_key FROM events WHERE id=8001", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(typed, "shared-key");
}
