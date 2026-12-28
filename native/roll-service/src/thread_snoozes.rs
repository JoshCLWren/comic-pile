//! Durable thread snoozes (#7903): the offer transaction is the first writer
//! of `thread_snoozes`, so a snooze becomes server state with an expiry
//! instead of only a browser-cookie hint. Every statement about the table
//! lives here; `roll_offer` adds only the read/write call sites. Browser
//! ids remain exclusion hints alongside the active durable rows.

use crate::{db, roll_pool::MAX_TEMPORARY_SNOOZES, ApiError};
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

/// This reader's active, non-expired snoozed thread ids, ascending (#7907).
pub(crate) async fn active_ids(
    conn: &impl deadpool_postgres::GenericClient,
    user_id: i32,
) -> Result<Vec<i32>, ApiError> {
    let rows = conn
        .query(
            "SELECT thread_id FROM thread_snoozes \
             WHERE user_id = $1 AND snoozed_until > now() ORDER BY thread_id ASC",
            &[&user_id],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows.iter().map(|row| row.get::<_, i32>(0)).collect())
}

/// Union this reader's active snoozes into the parsed exclusion set.
///
/// One indexed statement: the reader's username resolves to `users.id`, then
/// the `(user_id, snoozed_until)` index returns their unexpired rows.
pub(crate) async fn include_active(
    conn: &impl deadpool_postgres::GenericClient,
    username: &str,
    snoozed: &mut HashSet<i32>,
) -> Result<(), ApiError> {
    let rows = conn
        .query(
            "SELECT s.thread_id
             FROM users u
             JOIN thread_snoozes s ON s.user_id = u.id
             WHERE u.username = $1 AND s.snoozed_until > now()",
            &[&username],
        )
        .await
        .map_err(db::query_error)?;
    snoozed.extend(rows.iter().map(|row| row.get::<_, i32>(0)));
    Ok(())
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

/// Parse the browser's temporary snooze hints.
///
/// The hints are exclusion hints only: they can remove a thread from the
/// reported pool and can never add one, grant an issue, or change an
/// owner-scoped reading constraint.
pub(crate) fn parse_snoozed(raw: Option<&str>) -> Result<HashSet<i32>, ApiError> {
    let Some(raw) = raw else {
        return Ok(HashSet::new());
    };
    let mut snoozed = HashSet::new();
    let mut count = 0usize;
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let thread_id: i32 = part.parse().map_err(|e| {
            tracing::debug!(
                error_kind = crate::error_kind(&e),
                "preserved underlying error before mapping"
            );
            invalid_snoozes()
        })?;
        if thread_id <= 0 {
            return Err(invalid_snoozes());
        }
        count += 1;
        if count > MAX_TEMPORARY_SNOOZES {
            return Err(ApiError::Unprocessable(
                "Too many temporary snoozes".to_string(),
            ));
        }
        snoozed.insert(thread_id);
    }
    Ok(snoozed)
}

fn invalid_snoozes() -> ApiError {
    ApiError::Unprocessable("Invalid temporary snooze identifiers".to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;

    #[test]
    fn snooze_hints_are_bounded_positive_and_never_invent_a_thread() {
        assert!(parse_snoozed(None).unwrap().is_empty());
        assert!(parse_snoozed(Some("")).unwrap().is_empty());
        assert_eq!(
            parse_snoozed(Some("2, 7,2")).unwrap(),
            HashSet::from([2, 7]),
            "duplicate hints collapse into one exclusion"
        );
        for invalid in ["0", "-1", "abc", "1,x", "1.5"] {
            assert!(
                parse_snoozed(Some(invalid)).is_err(),
                "{invalid} must not become a thread exclusion"
            );
        }
        // Literal bounds pin the contract value itself, not the constant.
        let at_bound = (1..=200)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(parse_snoozed(Some(&at_bound)).expect("at bound").len(), 200);
        let too_many = (1..=201)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            parse_snoozed(Some(&too_many)).unwrap_err().status(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}
