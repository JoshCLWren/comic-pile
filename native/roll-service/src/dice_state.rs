//! Session-independent, owner-scoped logical dice projection for Roll #4405.
//! New mutations will record an explicit die_after; existing session-based
//! mutations remain on their current contracts until the coordinated cutover.
use crate::{auth::AuthenticatedUser, db, ApiError};
use tokio_postgres::{Client, Transaction};

pub const DEFAULT_DIE: i32 = 6;
pub const DICE_LADDER: [i32; 7] = [2, 4, 6, 8, 10, 12, 20];

/// Latest stored outcome, not a replay of events or a session-start clock.
/// Legacy 30/50/100 events remain stored unchanged; only their projection is
/// capped at d20. Roll offers without outcomes and actions that commit no
/// rating do not change dice state; a committed rating steps the die from any
/// source (#8338). Both timestamp and ID are needed for deterministic
/// ordering.
const LATEST_DIE_SQL: &str = "
SELECT die_after
FROM events
WHERE user_id = $1
  AND type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice')
  AND die_after IN (2, 4, 6, 8, 10, 12, 20, 30, 50, 100)
ORDER BY timestamp DESC, id DESC
LIMIT 1";

/// The same newest owner-scoped die outcome as a CTE over the `me` CTE.
///
/// The predicate and the ordering are identical to [`LATEST_DIE_SQL`]; only
/// the owner source differs, so the folded one-statement resource read and
/// the transaction read can never disagree about which outcome is current.
/// `newest_event_is_owner_scoped_and_ties_break_by_id` pins that equality.
pub(crate) const LATEST_DIE_CTE: &str = r#"die_state AS (
    SELECT die_after
    FROM events
    WHERE user_id = (SELECT user_id FROM me)
      AND type IN ('rate', 'snooze', 'undo', 'unsnooze', 'manual_die', 'reset_dice')
      AND die_after IN (2, 4, 6, 8, 10, 12, 20, 30, 50, 100)
    ORDER BY timestamp DESC, id DESC
    LIMIT 1
)"#;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DiceAction {
    /// A committed rating from any source (#8338). A rating at or above the
    /// reader's liked threshold steps the die down. A lower rating steps it up
    /// (#7504).
    RollRating { rating: f64, liked_threshold: f64 },
    Reroll,
    ManualSelect(i32),
    Reset,
}

/// Historic d30/d50/d100 outcomes become a *current* d20, without rewriting
/// the original event or treating past ratings as if they were new ratings.
pub fn projected_die(stored: Option<i32>) -> i32 {
    match stored {
        Some(30 | 50 | 100) => 20,
        Some(die) if DICE_LADDER.contains(&die) => die,
        _ => DEFAULT_DIE,
    }
}

/// Compute the outcome for one command. Callers persist the resulting
/// die_after once in the same transaction as the action, never pin a manual
/// selection, and use the returned value for the next logical command.
pub fn apply_action(current: i32, action: DiceAction) -> Result<i32, &'static str> {
    let position = DICE_LADDER
        .iter()
        .position(|&die| die == current)
        .ok_or("invalid current die")?;
    match action {
        DiceAction::Reset => Ok(DEFAULT_DIE),
        DiceAction::ManualSelect(die) => DICE_LADDER
            .contains(&die)
            .then_some(die)
            .ok_or("invalid manual die"),
        DiceAction::Reroll => Ok(DICE_LADDER[(position + 1).min(DICE_LADDER.len() - 1)]),
        DiceAction::RollRating {
            rating,
            liked_threshold,
        } if rating.is_finite() && (0.0..=5.0).contains(&rating) => {
            if rating >= liked_threshold {
                Ok(DICE_LADDER[position.saturating_sub(1)])
            } else {
                Ok(DICE_LADDER[(position + 1).min(DICE_LADDER.len() - 1)])
            }
        }
        DiceAction::RollRating { .. } => Err("invalid rating"),
    }
}

/// The reader's current logical die for a read-only caller (Roll bootstrap).
/// Event-derived only: the same predicate as [`current_die`], with the d6
/// default when the reader has no die-changing event. No legacy session die.
pub async fn owner_die(client: &Client, user: AuthenticatedUser) -> Result<i32, ApiError> {
    let row = client
        .query_opt(LATEST_DIE_SQL, &[&user.id()])
        .await
        .map_err(db::query_error)?;
    Ok(projected_die(row.map(|row| row.get::<_, i32>(0))))
}

/// Query just the newest effective event belonging to the authenticated user.
/// No session id, session expiration, snapshot, write, or unbounded replay.
pub async fn current_die(tx: &Transaction<'_>, user: AuthenticatedUser) -> Result<i32, ApiError> {
    let row = tx
        .query_opt(LATEST_DIE_SQL, &[&user.id()])
        .await
        .map_err(db::query_error)?;
    Ok(projected_die(row.map(|row| row.get::<_, i32>(0))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_reset_and_legacy_values() {
        assert_eq!(projected_die(None), 6);
        for old in [30, 50, 100] {
            assert_eq!(projected_die(Some(old)), 20);
        }
        for new in DICE_LADDER {
            assert_eq!(projected_die(Some(new)), new);
        }
        assert_eq!(projected_die(Some(5)), 6);
        assert_eq!(apply_action(20, DiceAction::Reset), Ok(6));
    }

    /// A Roll rating at the default liked threshold.
    fn rated(rating: f64) -> DiceAction {
        DiceAction::RollRating {
            rating,
            liked_threshold: crate::preferences::DEFAULT_LIKED_THRESHOLD,
        }
    }

    #[test]
    fn ratings_use_four_point_zero_and_both_boundaries() {
        assert_eq!(apply_action(6, rated(4.0)), Ok(4));
        assert_eq!(apply_action(6, rated(3.999)), Ok(8));
        assert_eq!(apply_action(6, rated(5.0)), Ok(4));
        assert_eq!(apply_action(2, rated(4.5)), Ok(2));
        assert_eq!(apply_action(20, rated(1.0)), Ok(20));
        assert_eq!(apply_action(20, DiceAction::Reroll), Ok(20));
        assert!(apply_action(6, rated(f64::NAN)).is_err());
        assert!(apply_action(6, rated(-1.0)).is_err());
    }

    #[test]
    fn the_liked_threshold_sets_the_step_direction() {
        // #7504: the same rating steps down at or above the reader's threshold
        // and up below it, at every allowed threshold edge.
        let step = |rating: f64, liked_threshold: f64| {
            apply_action(
                6,
                DiceAction::RollRating {
                    rating,
                    liked_threshold,
                },
            )
        };
        for (threshold, at, below) in [
            (0.5, 0.5, 0.0),
            (3.0, 3.0, 2.5),
            (3.5, 3.5, 3.0),
            (4.0, 4.0, 3.5),
            (5.0, 5.0, 4.5),
        ] {
            assert_eq!(step(at, threshold), Ok(4), "{at} at threshold {threshold}");
            assert_eq!(step(below, threshold), Ok(8), "{below} under {threshold}");
        }
        // 3.5 is liked for a 3.0 reader and not liked for a default reader.
        assert_eq!(step(3.5, 3.0), Ok(4));
        assert_eq!(step(3.5, 4.0), Ok(8));
        // The threshold never widens the valid rating range.
        assert!(step(5.5, 3.0).is_err());
        assert!(step(-0.5, 3.0).is_err());
    }

    #[test]
    fn repeated_snoozes_climb_then_a_good_rating_steps_down() {
        // Ported from the retired v1 tests/test_snooze_ladder_bug.py: a native
        // snooze (Reroll) climbs 6 -> 8 -> 10 -> 12 -> 20, holds at d20, and a
        // 4.0 rating then steps down one rung instead of falling to a stale die.
        let mut die = 6;
        let mut path = vec![die];
        for _ in 0..5 {
            die = apply_action(die, DiceAction::Reroll).unwrap();
            path.push(die);
        }
        die = apply_action(die, rated(4.0)).unwrap();
        path.push(die);
        assert_eq!(path, vec![6, 8, 10, 12, 20, 20, 12]);
    }

    #[test]
    fn manual_choice_is_not_pinned_and_a_committed_rating_steps_from_it() {
        let chosen = apply_action(6, DiceAction::ManualSelect(12)).unwrap();
        assert_eq!(chosen, 12);
        // #8338: a manual choice is not pinned. Any committed rating, from a
        // direct read or a Roll completion, steps the ladder from wherever the
        // reader currently sits.
        assert_eq!(apply_action(chosen, rated(4.5)), Ok(10));
        assert_eq!(apply_action(chosen, DiceAction::Reroll), Ok(20));
        assert_eq!(
            apply_action(6, DiceAction::ManualSelect(30)),
            Err("invalid manual die")
        );
    }

    #[tokio::test]
    async fn newest_event_is_owner_scoped_and_ties_break_by_id() {
        // CI can run this with the same disposable local PostgreSQL as other
        // Rust database tests. Do not connect to a production database.
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("disposable PostgreSQL");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let tx = client.transaction().await.unwrap();
        tx.batch_execute(
            "
            CREATE TEMP TABLE events (
                id integer NOT NULL, user_id integer NOT NULL,
                type text NOT NULL, die_after integer,
                timestamp timestamptz NOT NULL
            );
            INSERT INTO events VALUES
                (1, 10, 'rate', 8, '2026-10-29 10:00+00'),
                (2, 10, 'rate', 50, '2026-10-29 11:00+00'),
                (3, 20, 'reset_dice', 2, '2026-10-30 12:00+00'),
                (4, 10, 'direct_mark_read', NULL, '2026-10-30 12:00+00'),
                (5, 10, 'snooze', 12, '2026-10-29 11:00+00');
        ",
        )
        .await
        .unwrap();
        let read =
            |row: Option<tokio_postgres::Row>| projected_die(row.map(|row| row.get::<_, i32>(0)));
        assert_eq!(
            read(tx.query_opt(LATEST_DIE_SQL, &[&10_i32]).await.unwrap()),
            12
        );
        assert_eq!(
            read(tx.query_opt(LATEST_DIE_SQL, &[&20_i32]).await.unwrap()),
            2
        );
        assert_eq!(
            read(tx.query_opt(LATEST_DIE_SQL, &[&30_i32]).await.unwrap()),
            6
        );

        // The folded one-statement resource read composes the same CTE over
        // its own `me` CTE; both readers must resolve the same current die.
        let folded = format!(
            "WITH me AS (SELECT $1::int AS user_id),\n{LATEST_DIE_CTE}\n\
             SELECT die_after FROM die_state"
        );
        for owner in [10_i32, 20, 30] {
            let folded_die = read(tx.query_opt(&folded, &[&owner]).await.unwrap());
            assert_eq!(
                folded_die,
                read(tx.query_opt(LATEST_DIE_SQL, &[&owner]).await.unwrap()),
                "reader {owner}: the folded CTE and the transaction read agree"
            );
        }

        tx.rollback().await.unwrap();
    }
}
