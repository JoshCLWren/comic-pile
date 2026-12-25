//! Storage for pre-drawn next rolls (one row per branch) (#7507).
//!
//! Schema/repository only: no runtime behavior changes yet. Each reader keeps at
//! most one pre-drawn offer per branch; arming a branch discards the siblings so
//! only the chosen path can be consumed.
//!
//! Schema+repo slice (#7507): functions are exercised by integration tests and
//! wired by follow-up predraw slices; not yet referenced by runtime code.
#![allow(dead_code)]

use crate::{auth::AuthenticatedUser, db, roll_offer::OfferSequence, ApiError};
use serde_json::{json, Value};

/// The four possible branches a next roll can follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PredrawBranch {
    Fresh,
    Liked,
    NotLiked,
    Snooze,
}

impl PredrawBranch {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Liked => "liked",
            Self::NotLiked => "not_liked",
            Self::Snooze => "snooze",
        }
    }

    fn parse(value: &str) -> Result<Self, ApiError> {
        match value {
            "fresh" => Ok(Self::Fresh),
            "liked" => Ok(Self::Liked),
            "not_liked" => Ok(Self::NotLiked),
            "snooze" => Ok(Self::Snooze),
            _ => Err(ApiError::Internal("Invalid roll predraw branch".to_string())),
        }
    }
}

/// A stored pre-drawn roll offer for one reader/branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RollPredraw {
    pub user_id: i32,
    pub branch: PredrawBranch,
    pub source_offer: Option<i32>,
    pub pool_version: i64,
    pub die: i32,
    pub thread_id: i32,
    pub issue_id: Option<i32>,
    pub sequence: OfferSequence,
    pub armed: bool,
}

fn sequence_to_json(sequence: &OfferSequence) -> Value {
    json!({
        "face_landings": sequence.landings,
        "resolving_face": sequence.resolving_face,
        "direct_face": sequence.direct_face,
    })
}

fn sequence_from_json(value: Value) -> Result<OfferSequence, ApiError> {
    let landings = value
        .get("face_landings")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?
        .iter()
        .map(|entry| {
            entry
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let resolving_face = value
        .get("resolving_face")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?;
    let direct_face = value
        .get("direct_face")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| ApiError::Internal("Invalid roll predraw sequence".to_string()))?;
    Ok(OfferSequence {
        landings,
        resolving_face,
        direct_face,
    })
}

fn row_to_predraw(row: &tokio_postgres::Row) -> Result<RollPredraw, ApiError> {
    let branch_raw: String = row.try_get("branch").map_err(db::query_error)?;
    let sequence_text: String = row.try_get("sequence").map_err(db::query_error)?;
    let sequence_value: Value = serde_json::from_str(&sequence_text).map_err(|error| {
        tracing::error!(%error, "Invalid roll predraw sequence json");
        ApiError::Internal("Invalid roll predraw sequence".to_string())
    })?;
    Ok(RollPredraw {
        user_id: row.try_get("user_id").map_err(db::query_error)?,
        branch: PredrawBranch::parse(&branch_raw)?,
        source_offer: row.try_get("source_offer").map_err(db::query_error)?,
        pool_version: row.try_get("pool_version").map_err(db::query_error)?,
        die: row.try_get("die").map_err(db::query_error)?,
        thread_id: row.try_get("thread_id").map_err(db::query_error)?,
        issue_id: row.try_get("issue_id").map_err(db::query_error)?,
        sequence: sequence_from_json(sequence_value)?,
        armed: row.try_get("armed").map_err(db::query_error)?,
    })
}

const SELECT_COLUMNS: &str = "user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence::text AS sequence, armed";

/// Insert or replace the pre-drawn offer for one user/branch.
pub(crate) async fn upsert(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    predraw: &RollPredraw,
) -> Result<(), ApiError> {
    let sequence = sequence_to_json(&predraw.sequence).to_string();
    conn.execute(
        "INSERT INTO roll_predraws
            (user_id, branch, source_offer, pool_version, die, thread_id, issue_id, sequence, armed)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8::text::jsonb, $9)
         ON CONFLICT (user_id, branch) DO UPDATE SET
            source_offer = EXCLUDED.source_offer,
            pool_version = EXCLUDED.pool_version,
            die = EXCLUDED.die,
            thread_id = EXCLUDED.thread_id,
            issue_id = EXCLUDED.issue_id,
            sequence = EXCLUDED.sequence,
            armed = EXCLUDED.armed,
            created_at = now()",
        &[
            &user.id(),
            &predraw.branch.as_str(),
            &predraw.source_offer,
            &predraw.pool_version,
            &predraw.die,
            &predraw.thread_id,
            &predraw.issue_id,
            &sequence,
            &predraw.armed,
        ],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

/// Load the pre-drawn offer for one user/branch, if present.
pub(crate) async fn get(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    branch: PredrawBranch,
) -> Result<Option<RollPredraw>, ApiError> {
    let row = conn
        .query_opt(
            &format!(
                "SELECT {SELECT_COLUMNS} FROM roll_predraws WHERE user_id = $1 AND branch = $2"
            ),
            &[&user.id(), &branch.as_str()],
        )
        .await
        .map_err(db::query_error)?;
    row.as_ref().map(row_to_predraw).transpose()
}

/// Arm one branch and delete the sibling branches in a single statement.
///
/// Returns `true` when the named branch existed and was armed.
pub(crate) async fn arm(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
    branch: PredrawBranch,
) -> Result<bool, ApiError> {
    let row = conn
        .query_one(
            "WITH armed AS (
                UPDATE roll_predraws
                   SET armed = true
                 WHERE user_id = $1 AND branch = $2
             RETURNING 1
             ), deleted AS (
                DELETE FROM roll_predraws
                 WHERE user_id = $1 AND branch <> $2
                   AND EXISTS (SELECT 1 FROM armed)
             )
             SELECT EXISTS(SELECT 1 FROM armed) AS armed",
            &[&user.id(), &branch.as_str()],
        )
        .await
        .map_err(db::query_error)?;
    row.try_get("armed").map_err(db::query_error)
}

/// Atomically consume the armed pre-drawn offer for a user.
///
/// Returns the armed row (if any) and deletes it so it is single-use.
pub(crate) async fn take_armed(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
) -> Result<Option<RollPredraw>, ApiError> {
    let row = conn
        .query_opt(
            &format!(
                "DELETE FROM roll_predraws
                  WHERE user_id = $1 AND armed = true
                  RETURNING {SELECT_COLUMNS}"
            ),
            &[&user.id()],
        )
        .await
        .map_err(db::query_error)?;
    row.as_ref().map(row_to_predraw).transpose()
}

/// Clear all pre-drawn offers for a user.
pub(crate) async fn clear(
    conn: &impl deadpool_postgres::GenericClient,
    user: AuthenticatedUser,
) -> Result<u64, ApiError> {
    conn.execute("DELETE FROM roll_predraws WHERE user_id = $1", &[&user.id()])
        .await
        .map_err(db::query_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, test_support};
    use std::sync::Arc;

    fn sample_sequence(direct_face: usize) -> OfferSequence {
        OfferSequence {
            landings: vec![direct_face],
            resolving_face: direct_face,
            direct_face,
        }
    }

    fn predraw(user_id: i32, branch: PredrawBranch, thread_id: i32, issue_id: Option<i32>) -> RollPredraw {
        RollPredraw {
            user_id,
            branch,
            source_offer: None,
            pool_version: 7,
            die: 6,
            thread_id,
            issue_id,
            sequence: sample_sequence(2),
            armed: false,
        }
    }

    async fn seed_user_thread_issue(
        conn: &impl deadpool_postgres::GenericClient,
        suffix: &str,
    ) -> (i32, i32, i32) {
        let username = format!("predraw-{suffix}");
        let user_id: i32 = conn
            .query_one(
                "INSERT INTO users (username, email, password_hash, is_admin, created_at)
                 VALUES ($1, $2, 'hash', false, NOW()) RETURNING id",
                &[&username, &format!("{username}@example.com")],
            )
            .await
            .expect("insert user")
            .get(0);
        let thread_id: i32 = conn
            .query_one(
                "INSERT INTO threads (title, format, issues_remaining, queue_position, status, created_at, user_id, total_issues, reading_progress)
                 VALUES ('Thread', 'issue', 1, 1, 'active', NOW(), $1, 1, 'in_progress') RETURNING id",
                &[&user_id],
            )
            .await
            .expect("insert thread")
            .get(0);
        let issue_id: i32 = conn
            .query_one(
                "INSERT INTO issues (thread_id, issue_number, position, status, created_at)
                 VALUES ($1, '1', 1, 'unread', NOW()) RETURNING id",
                &[&thread_id],
            )
            .await
            .expect("insert issue")
            .get(0);
        (user_id, thread_id, issue_id)
    }

    async fn seed_roll_event(
        conn: &impl deadpool_postgres::GenericClient,
        user_id: i32,
        thread_id: i32,
    ) -> i32 {
        conn.query_one(
            "INSERT INTO events (type, user_id, selected_thread_id, die, result, timestamp)
             VALUES ('roll', $1, $2, 6, 1, NOW()) RETURNING id",
            &[&user_id, &thread_id],
        )
        .await
        .expect("insert event")
        .get(0)
    }

    #[tokio::test]
    async fn upsert_and_get_round_trip() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "upsert").await;
        let user = AuthenticatedUser::from_id(user_id);

        let mut row = predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id));
        row.source_offer = None;
        upsert(&conn, user, &row).await.expect("upsert");

        let loaded = get(&conn, user, PredrawBranch::Fresh)
            .await
            .expect("get")
            .expect("present");
        assert_eq!(loaded, row);

        // upsert replaces the existing row
        let mut updated = row.clone();
        updated.pool_version = 9;
        updated.die = 8;
        updated.armed = true;
        updated.sequence = OfferSequence {
            landings: vec![1, 2],
            resolving_face: 2,
            direct_face: 3,
        };
        upsert(&conn, user, &updated).await.expect("upsert update");
        let loaded = get(&conn, user, PredrawBranch::Fresh)
            .await
            .expect("get")
            .expect("present");
        assert_eq!(loaded, updated);
    }

    #[tokio::test]
    async fn get_returns_none_when_missing() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, _, _) = seed_user_thread_issue(&conn, "get-none").await;
        let user = AuthenticatedUser::from_id(user_id);

        let loaded = get(&conn, user, PredrawBranch::Liked).await.expect("get");
        assert!(loaded.is_none());
    }

    #[tokio::test]
    async fn arm_arms_selected_branch_and_deletes_siblings() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "arm").await;
        let user = AuthenticatedUser::from_id(user_id);

        for branch in [
            PredrawBranch::Fresh,
            PredrawBranch::Liked,
            PredrawBranch::NotLiked,
            PredrawBranch::Snooze,
        ] {
            upsert(&conn, user, &predraw(user_id, branch, thread_id, Some(issue_id)))
                .await
                .expect("upsert");
        }

        let armed = arm(&conn, user, PredrawBranch::Liked).await.expect("arm");
        assert!(armed);

        let liked = get(&conn, user, PredrawBranch::Liked)
            .await
            .expect("get")
            .expect("liked present");
        assert!(liked.armed);

        for branch in [PredrawBranch::Fresh, PredrawBranch::NotLiked, PredrawBranch::Snooze] {
            let row = get(&conn, user, branch).await.expect("get");
            assert!(row.is_none(), "{branch:?} should be deleted by arm()");
        }
    }

    #[tokio::test]
    async fn arm_returns_false_when_branch_missing() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "arm-missing").await;
        let user = AuthenticatedUser::from_id(user_id);

        upsert(&conn, user, &predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id)))
            .await
            .expect("upsert");
        let armed = arm(&conn, user, PredrawBranch::Snooze).await.expect("arm");
        assert!(!armed);
        // existing other branch remains untouched when target missing
        let fresh = get(&conn, user, PredrawBranch::Fresh).await.expect("get").expect("fresh");
        assert!(!fresh.armed);
    }

    #[tokio::test]
    async fn take_armed_returns_and_deletes_armed_row() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "take").await;
        let user = AuthenticatedUser::from_id(user_id);

        let mut row = predraw(user_id, PredrawBranch::Snooze, thread_id, Some(issue_id));
        row.armed = true;
        upsert(&conn, user, &row).await.expect("upsert");

        let taken = take_armed(&conn, user).await.expect("take").expect("taken");
        assert_eq!(taken, row);

        let again = take_armed(&conn, user).await.expect("take again");
        assert!(again.is_none(), "take_armed must be single-use");
    }

    #[tokio::test]
    async fn take_armed_is_single_use_under_two_concurrent_callers() {
        let state = test_support::test_state(2).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "race").await;
        let user = AuthenticatedUser::from_id(user_id);

        let mut row = predraw(user_id, PredrawBranch::Fresh, thread_id, Some(issue_id));
        row.armed = true;
        upsert(&conn, user, &row).await.expect("upsert");

        let state_a: Arc<crate::AppState> = Arc::clone(&state);
        let state_b: Arc<crate::AppState> = Arc::clone(&state);
        let (a, b) = tokio::join!(
            async move {
                let conn = db::checkout(&state_a).await.expect("checkout a");
                take_armed(&conn, user).await.expect("take a")
            },
            async move {
                let conn = db::checkout(&state_b).await.expect("checkout b");
                take_armed(&conn, user).await.expect("take b")
            }
        );

        let got = [a, b].into_iter().flatten().collect::<Vec<_>>();
        assert_eq!(got.len(), 1, "exactly one concurrent caller should consume the armed row");
        assert_eq!(got[0], row);

        let conn = db::checkout(&state).await.expect("checkout");
        let remaining = take_armed(&conn, user).await.expect("take after race");
        assert!(remaining.is_none());
    }

    #[tokio::test]
    async fn clear_removes_all_rows_for_user() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "clear").await;
        let user = AuthenticatedUser::from_id(user_id);

        for branch in [PredrawBranch::Fresh, PredrawBranch::Liked] {
            upsert(&conn, user, &predraw(user_id, branch, thread_id, Some(issue_id)))
                .await
                .expect("upsert");
        }
        // another user's row should not be deleted
        let (other_user_id, other_thread, other_issue) = seed_user_thread_issue(&conn, "clear-other").await;
        let other = AuthenticatedUser::from_id(other_user_id);
        upsert(&conn, other, &predraw(other_user_id, PredrawBranch::Fresh, other_thread, Some(other_issue)))
            .await
            .expect("upsert other");

        let deleted = clear(&conn, user).await.expect("clear");
        assert_eq!(deleted, 2);

        assert!(get(&conn, user, PredrawBranch::Fresh).await.expect("get").is_none());
        assert!(get(&conn, user, PredrawBranch::Liked).await.expect("get").is_none());
        assert!(get(&conn, other, PredrawBranch::Fresh).await.expect("get other").is_some());
    }

    #[tokio::test]
    async fn upsert_accepts_source_offer_event() {
        let state = test_support::test_state(1).await.expect("test db");
        let _guard = test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.expect("checkout");
        let (user_id, thread_id, issue_id) = seed_user_thread_issue(&conn, "source").await;
        let user = AuthenticatedUser::from_id(user_id);
        let event_id = seed_roll_event(&conn, user_id, thread_id).await;

        let mut row = predraw(user_id, PredrawBranch::Liked, thread_id, Some(issue_id));
        row.source_offer = Some(event_id);
        upsert(&conn, user, &row).await.expect("upsert");

        let loaded = get(&conn, user, PredrawBranch::Liked)
            .await
            .expect("get")
            .expect("present");
        assert_eq!(loaded.source_offer, Some(event_id));
    }
}
