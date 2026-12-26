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
