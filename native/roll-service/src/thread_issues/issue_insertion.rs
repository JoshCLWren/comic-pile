//! Issue seating inside one thread: natural ordering, tracking re-derivation
//! and the Queue slot that keeps a joined thread valid.
//!
//! Every writer that adds issue rows to an existing thread (the thread issue
//! creator and the volume-qualified ComicVine issue import) seats the new rows
//! in the thread's natural issue order under the deferred
//! `uq_issue_thread_position` constraint, then re-derives the tracking counters
//! and restores a valid active Queue slot.

use super::EXCLUDED_STATUS;
use crate::{db, ApiError};
use tokio_postgres::Transaction;
pub(super) fn add_one_decimal(value: &str) -> String {
    let mut digits: Vec<u8> = value.bytes().collect();
    for i in (0..digits.len()).rev() {
        if digits[i] == b'9' {
            digits[i] = b'0';
        } else {
            digits[i] += 1;
            return digits.iter().map(|b| *b as char).collect();
        }
    }
    let mut out = String::with_capacity(digits.len() + 1);
    out.push('1');
    out.extend(digits.iter().map(|b| *b as char));
    out
}

/// Sort key of an ordinary issue number (`^[1-9][0-9]*$`): digit-string length
/// then lexical order equals integer order for canonical digit strings of any
/// length, so no integer overflow is possible.
fn ordinary_key(issue_number: &str) -> Option<(usize, &str)> {
    let mut bytes = issue_number.bytes();
    let first = bytes.next()?;
    if !(b'1'..=b'9').contains(&first) || !bytes.all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((issue_number.len(), issue_number))
}

/// Port of `app.utils.issue_natural_order.natural_issue_order`.
pub(crate) fn natural_issue_order(existing: &[String], incoming: &[String]) -> Option<Vec<String>> {
    let mut new_keyed: Vec<((usize, &str), &String)> = Vec::new();
    for number in incoming {
        new_keyed.push((ordinary_key(number)?, number));
    }
    let existing_keyed: Vec<((usize, &str), &String)> = existing
        .iter()
        .filter_map(|number| ordinary_key(number).map(|key| (key, number)))
        .collect();

    if existing_keyed.len() == existing.len() {
        // A saved all-numeric order that is not ascending is reader-authored
        // (or an intentionally nonmonotonic series), not a sorting defect to
        // silently repair while inserting another issue. #4654: fall back to
        // the caller's append/accepted-anchor path so every existing Issue ID
        // keeps its relative order. Numeric resort stays a previewed choice.
        if existing_keyed.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
            return None;
        }
        let mut merged: Vec<((usize, &str), &String)> = existing_keyed;
        merged.extend(new_keyed);
        merged.sort_by(|left, right| left.0.cmp(&right.0));
        return Some(merged.into_iter().map(|(_, label)| label.clone()).collect());
    }

    if existing_keyed.is_empty() {
        return None;
    }
    let keys: Vec<(usize, &str)> = existing_keyed.iter().map(|(key, _)| *key).collect();
    if keys.windows(2).any(|pair| pair[0] > pair[1]) {
        return None;
    }

    let mut result: Vec<String> = existing.to_vec();
    new_keyed.sort_by(|left, right| left.0.cmp(&right.0));
    for (key, label) in new_keyed {
        let slot = result.iter().position(|current| {
            ordinary_key(current).is_some_and(|existing_key| existing_key > key)
        });
        match slot {
            Some(index) => result.insert(index, label.clone()),
            None => {
                // Beyond the maximum, anchor after the last ordinary number rather
                // than after any irregular labels saved at the tail.
                let last_numbered = result
                    .iter()
                    .rposition(|current| ordinary_key(current).is_some());
                if let Some(index) = last_numbered {
                    result.insert(index + 1, label.clone());
                } else {
                    result.push(label.clone());
                }
            }
        }
    }
    Some(result)
}

/// Insert one issue number into a saved order with exactly the result
/// `natural_issue_order(existing, &[number])` would produce (appending when
/// that returns `None`), without cloning and re-sorting the whole order for
/// every inserted number (#7109). Adoption materialization seats new issues
/// one at a time; seating 2,000 numbers through the full recompute was
/// O(n² log n) string clones, while this insertion is one O(n) key scan with
/// a single memmove. The equivalence is pinned by a unit test against
/// [`natural_issue_order`] over ordinary, irregular, descending and
/// non-numeric saved orders.
pub(crate) fn insert_number_in_natural_order(existing: &mut Vec<String>, number: String) {
    let Some(new_key) = ordinary_key(&number) else {
        existing.push(number);
        return;
    };
    let keys: Vec<Option<(usize, &str)>> = existing.iter().map(|n| ordinary_key(n)).collect();
    let ordinary_count = keys.iter().filter(|key| key.is_some()).count();
    if ordinary_count == existing.len() {
        // All-ordinary saved order: a non-ascending order is reader-authored
        // and appends (#4654); otherwise seat at the sorted position, after
        // any equal key (stable-merge parity).
        if keys
            .windows(2)
            .any(|pair| matches!(pair, [Some(a), Some(b)] if a >= b))
        {
            existing.push(number);
            return;
        }
        let position = keys
            .iter()
            .position(|key| key.is_some_and(|k| k > new_key))
            .unwrap_or(existing.len());
        existing.insert(position, number);
        return;
    }
    if ordinary_count == 0 {
        existing.push(number);
        return;
    }
    let ordinary_keys: Vec<(usize, &str)> = keys.iter().filter_map(|key| *key).collect();
    if ordinary_keys.windows(2).any(|pair| pair[0] > pair[1]) {
        existing.push(number);
        return;
    }
    if let Some(position) = keys.iter().position(|key| key.is_some_and(|k| k > new_key)) {
        existing.insert(position, number);
        return;
    }
    let last_numbered = keys.iter().rposition(|key| key.is_some()).unwrap_or(0);
    existing.insert(last_numbered + 1, number);
}

/// Counters derived from a thread's issue rows
/// (`issue_tracking.derive_thread_issue_tracking_state`).
pub(super) struct TrackingState {
    pub(super) total: i32,
    pub(super) next_unread: Option<i32>,
}

/// Re-derive and persist the thread counters, then return them
/// (`issue_tracking.apply_thread_issue_tracking_state`).
pub(super) async fn apply_tracking_state(
    tx: &Transaction<'_>,
    thread_id: i32,
) -> Result<TrackingState, ApiError> {
    let rows = tx
        .query(
            "SELECT id, status FROM issues WHERE thread_id = $1
             AND merged_into_issue_id IS NULL ORDER BY position",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let total = rows.len() as i32;
    let mut remaining = 0;
    let mut next_unread = None;
    for row in &rows {
        let status: String = row.get(1);
        if status == "unread" {
            remaining += 1;
            if next_unread.is_none() {
                next_unread = Some(row.get::<_, i32>(0));
            }
        }
    }
    let progress = if remaining == 0 {
        "completed"
    } else if remaining == total {
        "not_started"
    } else {
        "in_progress"
    };
    tx.execute(
        "UPDATE threads SET total_issues = $2, issues_remaining = $3, next_unread_issue_id = $4, \
         reading_progress = $5, is_blocked = CASE WHEN $3 = 0 THEN false ELSE is_blocked END \
         WHERE id = $1",
        &[&thread_id, &total, &remaining, &next_unread, &progress],
    )
    .await
    .map_err(db::query_error)?;
    Ok(TrackingState { total, next_unread })
}

/// After a writer inserts unread issue rows into an existing thread, re-derive
/// its counters and restore a valid active Queue slot. An excluded thread keeps
/// its exclusion; a completed thread that receives unread work reopens at the
/// front of the Queue, exactly like the thread issue creator.
pub(crate) async fn settle_thread_after_issue_insert(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<(), ApiError> {
    let row = tx
        .query_one(
            "SELECT status, queue_position FROM threads WHERE id = $1 AND user_id = $2 FOR UPDATE",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let status: String = row.get(0);
    let queue_position: i32 = row.get(1);
    let tracking = apply_tracking_state(tx, thread_id).await?;
    if tracking.next_unread.is_none() || status == EXCLUDED_STATUS {
        return Ok(());
    }
    if status == "completed" {
        tx.execute(
            "UPDATE threads SET queue_position = queue_position + 1 \
             WHERE user_id = $1 AND status = 'active'",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
        tx.execute(
            "UPDATE threads SET status = 'active', queue_position = 1 WHERE id = $1",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    } else if queue_position < 1 {
        let max: Option<i32> = tx
            .query_one(
                "SELECT max(queue_position) FROM threads \
                 WHERE user_id = $1 AND status = 'active' AND queue_position >= 1",
                &[&user_id],
            )
            .await
            .map_err(db::query_error)?
            .get(0);
        tx.execute(
            "UPDATE threads SET status = 'active', queue_position = $2 WHERE id = $1",
            &[&thread_id, &(max.unwrap_or(0) + 1)],
        )
        .await
        .map_err(db::query_error)?;
    }
    Ok(())
}

/// Seat one new issue in a thread's natural order, shifting every later
/// position under the deferred unique constraint. Falls back to appending when
/// the existing labels are irregular (the same rule as
/// [`natural_issue_order`]). Returns the created issue id.
pub(crate) async fn insert_issue_in_natural_order(
    tx: &Transaction<'_>,
    thread_id: i32,
    number: &str,
) -> Result<i32, ApiError> {
    let rows = tx
        .query(
            "SELECT issue_number, position FROM issues WHERE thread_id = $1 \
             ORDER BY position, id FOR UPDATE",
            &[&thread_id],
        )
        .await
        .map_err(db::query_error)?;
    let existing: Vec<(String, i32)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
    let max_position = existing
        .iter()
        .map(|(_, position)| *position)
        .max()
        .unwrap_or(0);
    let existing_numbers: Vec<String> = existing
        .iter()
        .map(|(existing_number, _)| existing_number.clone())
        .collect();
    let target = match natural_issue_order(&existing_numbers, &[number.to_owned()]) {
        Some(order) => order
            .iter()
            .position(|label| label == number)
            .and_then(|index| existing.get(index).map(|(_, position)| *position))
            .unwrap_or(max_position + 1),
        None => max_position + 1,
    };
    tx.execute("SET CONSTRAINTS uq_issue_thread_position DEFERRED", &[])
        .await
        .map_err(db::query_error)?;
    tx.execute(
        "UPDATE issues SET position = position + 1 \
         WHERE thread_id = $1 AND position >= $2",
        &[&thread_id, &target],
    )
    .await
    .map_err(db::query_error)?;
    let row = tx
        .query_one(
            "INSERT INTO issues (thread_id, issue_number, position, status, created_at) \
             VALUES ($1, $2, $3, 'unread', NOW()) RETURNING id",
            &[&thread_id, &number, &target],
        )
        .await
        .map_err(db::query_error)?;
    Ok(row.get(0))
}
