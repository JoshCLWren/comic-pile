use super::{ints, reader_with_series};

/// #7493: Undo removes just the passed series from the browser-owned snooze
/// set. The mounted eligible API must return its exact issue again even
/// though the replacement offer, not the snooze, is now the newest event.
#[tokio::test]
async fn undo_after_reroll_returns_the_passed_issue_to_the_eligible_die() {
    let (reader, _) = reader_with_series(4).await;
    let before = reader.eligible(&[]).await;
    let first = reader.fresh_offer(&[]).await;
    let thread = first["thread_id"].as_i64().unwrap() as i32;
    let issue = first["issue_id"].as_i64().unwrap() as i32;
    let replacement = reader.offer(&[]).await;
    assert_eq!(replacement["snoozed_thread_id"], thread);
    assert_ne!(replacement["thread_id"], thread);
    let snoozed = reader.eligible(&[thread]).await;
    assert!(!ints(&snoozed, "thread_ids").contains(&thread));
    assert!(!ints(&snoozed, "issue_ids").contains(&issue));
    let undo = reader.unsnooze(thread).await;
    assert_eq!(undo["unsnoozed_thread_id"], thread);
    let restored = reader.eligible(&[]).await;
    assert_eq!(ints(&restored, "thread_ids"), ints(&before, "thread_ids"));
    assert_eq!(ints(&restored, "issue_ids"), ints(&before, "issue_ids"));
    assert!(ints(&restored, "issue_ids").contains(&issue));
}

/// #7513: a snooze and an unsnooze return the Roll resources they changed,
/// and each one equals a fresh read of that resource.
#[tokio::test]
async fn snooze_and_unsnooze_return_what_a_fresh_read_returns() {
    let (reader, _) = reader_with_series(4).await;
    let first = reader.fresh_offer(&[]).await;
    let thread = first["thread_id"].as_i64().unwrap() as i32;

    let snooze = reader.offer(&[]).await;
    assert_eq!(snooze["snoozed_thread_id"], thread);
    assert_written_through(&reader, &snooze, &[thread]).await;

    let (status, undo) = reader
        .send(
            "POST",
            &format!("/api/v2/roll/unsnooze?snoozed={thread}"),
            Some(serde_json::json!({"thread_id": thread})),
            &[],
        )
        .await;
    assert_eq!(status, axum::http::StatusCode::OK, "unsnooze: {undo}");
    assert_eq!(undo["unsnoozed_thread_id"], thread);
    assert_written_through(&reader, &undo, &[]).await;
}

/// A fresh Roll snoozes nothing, so it carries none of the write-through
/// fields and the browser keeps its existing reads.
#[tokio::test]
async fn a_fresh_roll_carries_no_write_through_fields() {
    let (reader, _) = reader_with_series(3).await;
    let fresh = reader.fresh_offer(&[]).await;
    for field in [
        "die_state",
        "eligible_issue_ids",
        "pool_version",
        "snoozed_thread_ids",
    ] {
        assert!(
            fresh.get(field).is_none(),
            "{field} on a fresh roll: {fresh}"
        );
    }
}

async fn assert_written_through(reader: &super::Reader, body: &serde_json::Value, snoozed: &[i32]) {
    let (status, die) = reader
        .send("GET", "/api/v2/roll/die-state", None, &[])
        .await;
    assert_eq!(status, axum::http::StatusCode::OK, "die-state: {die}");
    let pool = reader.eligible(snoozed).await;
    assert_eq!(body["die_state"], die, "die_state: {body}");
    assert_eq!(
        body["eligible_issue_ids"], pool,
        "eligible_issue_ids: {body}"
    );
    assert_eq!(
        body["pool_version"], pool["pool_version"],
        "pool_version: {body}"
    );
    assert_eq!(ints(body, "snoozed_thread_ids"), snoozed.to_vec());
}

/// #7923: unsnooze is a dice command and must dual-write the typed key.
#[tokio::test]
async fn unsnooze_persists_typed_dice_command_key() {
    let (reader, _) = reader_with_series(3).await;
    let first = reader.fresh_offer(&[]).await;
    let thread = first["thread_id"].as_i64().unwrap() as i32;
    reader.offer(&[]).await; // snooze it
    let undo = reader.unsnooze(thread).await;
    assert_eq!(undo["unsnoozed_thread_id"], thread);

    let conn = reader.state.pool.get().await.unwrap();
    let row = conn
        .query_one(
            "SELECT dice_command_key, context->>'dice_command_key'
             FROM events
             WHERE user_id = $1 AND type = 'unsnooze' AND thread_id = $2
             ORDER BY id DESC LIMIT 1",
            &[&reader.user_id, &thread],
        )
        .await
        .unwrap();
    let typed: Option<String> = row.get(0);
    let json_key: Option<String> = row.get(1);
    assert!(typed.is_some(), "typed dice_command_key must be written");
    assert_eq!(typed, json_key);
}
