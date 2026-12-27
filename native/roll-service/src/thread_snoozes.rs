//! Durable thread snoozes (#7903): the offer transaction is the first writer
//! of `thread_snoozes`, so a snooze becomes server state with an expiry
//! instead of only a browser-cookie hint. Every statement about the table
//! lives here; `roll_offer` adds only the read/write call sites. Browser
//! ids remain exclusion hints alongside the active durable rows.

use crate::{db, ApiError};
use std::collections::HashSet;

/// Exclude only this reader's unexpired snoozes in the current eligible frontier.
pub(crate) async fn active_exclusions(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    eligible: &HashSet<i32>,
) -> Result<Vec<i32>, ApiError> {
    let rows = tx
        .query(
            "SELECT thread_id FROM thread_snoozes WHERE user_id = $1 AND snoozed_until > now()",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| row.get::<_, i32>(0))
        .filter(|id| eligible.contains(id))
        .collect())
}

/// Remove one snooze in the caller's unsnooze transaction.
pub(crate) async fn remove_snooze(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    thread_id: i32,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM thread_snoozes WHERE user_id = $1 AND thread_id = $2",
        &[&user_id, &thread_id],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Remove the reader's snoozes in a new Reset Dice event transaction.
pub(crate) async fn clear_snoozes(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
) -> Result<(), ApiError> {
    tx.execute("DELETE FROM thread_snoozes WHERE user_id = $1", &[&user_id])
        .await
        .map_err(db::query_error)?;
    Ok(())
}

/// Record one snooze inside the caller's offer transaction, purging the
/// reader's expired rows in the same transaction (retention on write, no
/// cron). A second snooze of the same thread updates its row.
///
/// `snoozed_until` is the reader's next local midnight when `timezone` is a
/// valid IANA name, otherwise `now() + interval '1 day'`: a snoozed comic
/// returns the next day, and no session row survives to copy an expected
/// expiry from. No row cap: expiry plus the purge is the retention.
pub(crate) async fn record_snooze(
    tx: &tokio_postgres::Transaction<'_>,
    user_id: i32,
    thread_id: i32,
    timezone: Option<&str>,
) -> Result<(), ApiError> {
    tx.execute(
        "DELETE FROM thread_snoozes WHERE user_id = $1 AND snoozed_until <= now()",
        &[&user_id],
    )
    .await
    .map_err(db::query_error)?;
    let zone = timezone.and_then(crate::timezone::browser_timezone);
    match zone.as_deref() {
        Some(zone) => {
            tx.execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_at, snoozed_until)
                 VALUES ($1, $2, now(),
                         (((now() AT TIME ZONE $3)::date + 1)::timestamp AT TIME ZONE $3))
                 ON CONFLICT (user_id, thread_id) DO UPDATE
                    SET snoozed_at = EXCLUDED.snoozed_at,
                        snoozed_until = EXCLUDED.snoozed_until",
                &[&user_id, &thread_id, &zone],
            )
            .await
            .map_err(db::query_error)?;
        }
        None => {
            tx.execute(
                "INSERT INTO thread_snoozes (user_id, thread_id, snoozed_at, snoozed_until)
                 VALUES ($1, $2, now(), now() + interval '1 day')
                 ON CONFLICT (user_id, thread_id) DO UPDATE
                    SET snoozed_at = EXCLUDED.snoozed_at,
                        snoozed_until = EXCLUDED.snoozed_until",
                &[&user_id, &thread_id],
            )
            .await
            .map_err(db::query_error)?;
        }
    }
    Ok(())
}
