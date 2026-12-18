//! Explicit Reset Dice command for the sessionless Roll flow.
//!
//! Reset records one `reset_dice` event (die becomes d6), discards any pending
//! offer, and never deletes reading progress or past ratings. The retired
//! session bridge is not written (#3230); the browser clears its snooze
//! cookie, and the `reset_dice` event retires the event-derived pending offer.
use crate::{
    auth::AuthenticatedUser,
    db,
    dice_api::Pending,
    dice_mutation::{self, DiceCommand},
    ApiError, AppState,
};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio_postgres::IsolationLevel;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResetDiceRequest {
    pub idempotency_key: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ResetDiceResponse {
    pub die: i32,
    pub replayed: bool,
}

/// Record the reset event in one transaction. The `reset_dice` event is the
/// durable record: it retires the event-derived pending offer and steps the
/// die, and no sessions row is read or written (#3230: the legacy bridge is
/// retired). Extracted so the real write path can run against disposable
/// PostgreSQL.
pub(crate) async fn persist_reset(
    tx: &tokio_postgres::Transaction<'_>,
    user: AuthenticatedUser,
    idempotency_key: &str,
) -> Result<dice_mutation::DiceMutation, ApiError> {
    dice_mutation::persist_in_transaction(tx, user, idempotency_key, &DiceCommand::Reset).await
}

#[utoipa::path(
    post,
    path = "/api/v2/roll/reset",
    tag = "roll",
    operation_id = "reset",
    request_body = ResetDiceRequest,
    responses(
        (status = 200, description = "Reset die command receipt", body = ResetDiceResponse),
        (status = 400, description = "Body is not valid JSON (plain text)"),
        (status = 415, description = "Body is not application/json (plain text)"),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 409, description = "Reading session changed during the reset", body = crate::ErrorBody<'static>),
        (status = 422, description = "Invalid idempotency key, or the JSON body does not match the request schema (plain text)", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn reset(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ResetDiceRequest>,
) -> Result<Json<ResetDiceResponse>, ApiError> {
    dice_mutation::validate(&request.idempotency_key, &DiceCommand::Reset)?;
    let mut pending = Pending::new(db::checkout(&state).await?);
    let tx = pending
        .connection()
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(db::query_error)?;
    // The write transaction's first statement is the per-reader advisory lock.
    tx.query_one(
        "SELECT pg_advisory_xact_lock($1::bigint)",
        &[&(user.id() as i64)],
    )
    .await
    .map_err(db::query_error)?;

    let mutation = persist_reset(&tx, user, &request.idempotency_key).await?;
    tx.commit().await.map_err(db::query_error)?;
    pending.release();
    Ok(Json(ResetDiceResponse {
        die: mutation.die_after,
        replayed: mutation.replayed,
    }))
}

/// The documented operations in this module, registered from their handlers
/// for both the application router and the canonical OpenAPI document (#6758).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(reset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, router};
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    #[test]
    fn request_shape_requires_a_valid_explicit_key() {
        assert!(serde_json::from_str::<ResetDiceRequest>(
            r#"{"idempotency_key":"reset-dice-0123456789"}"#
        )
        .is_ok());
        assert!(serde_json::from_str::<ResetDiceRequest>(r#"{}"#).is_err());
        assert!(serde_json::from_str::<ResetDiceRequest>(
            r#"{"idempotency_key":"reset-dice-0123456789","user_id":9}"#
        )
        .is_err());
        assert!(dice_mutation::validate("short", &DiceCommand::Reset).is_err());
        assert!(dice_mutation::validate("reset dice key", &DiceCommand::Reset).is_err());
    }

    #[tokio::test]
    async fn reset_requires_authentication_before_database_access() {
        let config = Config::from_lookup(|name| match name {
            "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
            "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
            _ => None,
        })
        .unwrap();
        let app = router(Arc::new(AppState::new(config).unwrap()));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v2/roll/reset")
                    .header("content-type", "application/json")
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(r#"{"idempotency_key":"reset-dice-0123456789"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    /// Reset the canonical Alembic schema, seed `statements`, and hold the lock.
    async fn seeded(
        url: &str,
        statements: &str,
    ) -> (tokio_postgres::Client, tokio::sync::MutexGuard<'static, ()>) {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL required");
        let guard = crate::test_support::reset_for_test(&state).await;
        let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
            .await
            .expect("disposable Postgres");
        tokio::spawn(async move {
            let _ = connection.await;
        });
        client
            .batch_execute(statements)
            .await
            .expect("seed canonical schema");
        (client, guard)
    }

    /// The event-derived pending offer from the newest offer-setting event,
    /// retired by `reset_dice` or a Roll-offer completion (#3230).
    async fn derived_pending(
        client: &mut tokio_postgres::Client,
        user: AuthenticatedUser,
    ) -> Option<(i32, Option<i32>)> {
        let tx = client.transaction().await.unwrap();
        let pending = crate::reading_session_write::event_pending_offer(&tx, user)
            .await
            .unwrap();
        tx.rollback().await.unwrap();
        pending
    }

    /// #3230: reset records the `reset_dice` event, which retires the
    /// event-derived pending offer; the legacy sessions bridge is inert and
    /// is never read or written.
    #[tokio::test]
    async fn persist_reset_records_d6_and_retires_the_event_derived_pending() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (mut client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'First', 1, 'active', 1),
                        (20, 1, 'Second', 1, 'active', 2);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1),
                        (200, 20, '1', 'unread', now(), 1);
                 INSERT INTO sessions
                     (id, user_id, started_at, start_die, pending_thread_id,
                      pending_issue_id, pending_thread_updated_at)
                 VALUES (1, 1, NOW(), 6, 10, 100, NOW());
                 INSERT INTO events (user_id, type, selected_thread_id, issue_id,
                                     die, result, context, timestamp)
                 VALUES (1, 'roll', 10, 100, 6, 1,
                         '{"roll_offer_key":"reset-fixture-offer"}'::json, NOW());
                 INSERT INTO events (user_id, type, die, die_after, context)
                 VALUES (1, 'manual_die', 6, 20, '{}'::json);"#,
        )
        .await;
        let user = AuthenticatedUser::for_test(1);

        assert_eq!(
            derived_pending(&mut client, user).await,
            Some((10, Some(100))),
            "the seeded offer is the event-derived pending before reset"
        );

        let tx = client.transaction().await.unwrap();
        let mutation = persist_reset(&tx, user, "reset-dice-test-001")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(mutation.die_after, 6);
        assert!(!mutation.replayed);

        let event = client
            .query_one(
                "SELECT type,user_id,die,die_after,context->>'dice_command_key'
                 FROM events WHERE id=$1",
                &[&mutation.event_id],
            )
            .await
            .unwrap();
        assert_eq!(event.get::<_, String>(0), "reset_dice");
        assert_eq!(event.get::<_, i32>(1), 1);
        assert_eq!(event.get::<_, i32>(2), 20);
        assert_eq!(event.get::<_, i32>(3), 6);
        assert_eq!(event.get::<_, String>(4), "reset-dice-test-001");

        // The reset_dice event retires the pending offer for every reader.
        assert_eq!(
            derived_pending(&mut client, user).await,
            None,
            "reset retires the event-derived pending offer"
        );
        // #3230: the legacy bridge is inert storage — reset leaves it alone.
        let untouched = client
            .query_one(
                "SELECT pending_thread_id,pending_issue_id
                 FROM sessions WHERE id=1",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(untouched.get::<_, i32>(0), 10);
        assert_eq!(untouched.get::<_, Option<i32>>(1), Some(100));

        // A committed retry is a read-only replay: no second event and the
        // newer event-derived state is untouched.
        client
            .execute(
                r#"INSERT INTO events (user_id, type, selected_thread_id, issue_id,
                                     die, result, context, timestamp)
                 VALUES (1, 'roll', 20, 200, 6, 1,
                         '{"roll_offer_key":"reset-fixture-newer-offer"}'::json, NOW())"#,
                &[],
            )
            .await
            .unwrap();
        let tx = client.transaction().await.unwrap();
        let replay = persist_reset(&tx, user, "reset-dice-test-001")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert!(replay.replayed);
        assert_eq!(replay.event_id, mutation.event_id);
        assert_eq!(
            derived_pending(&mut client, user).await,
            Some((20, Some(200))),
            "a replay must not retire a newer pending offer"
        );
        let count = client
            .query_one(
                "SELECT count(*)::int FROM events WHERE type='reset_dice'",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(count.get::<_, i32>(0), 1);
    }

    /// #3230: reset never writes the sessions table; a legacy bridge row
    /// survives untouched while the event stream carries the reset.
    #[tokio::test]
    async fn persist_reset_leaves_the_legacy_bridge_untouched() {
        let _admin = crate::test_support::required_test_admin_url();
        let url = crate::test_support::database_url().await;
        let (mut client, _db) = seeded(
            &url,
            r#"INSERT INTO users (id, username) VALUES (1, 'reader-1');
                 INSERT INTO threads
                     (id, user_id, title, issues_remaining, status, queue_position)
                 VALUES (10, 1, 'First', 1, 'active', 1),
                        (20, 1, 'Second', 1, 'active', 2);
                 INSERT INTO issues
                     (id, thread_id, issue_number, status, created_at, position)
                 VALUES (100, 10, '1', 'unread', now(), 1),
                        (200, 20, '1', 'unread', now(), 1);
                 INSERT INTO sessions
                     (id, user_id, started_at, start_die, pending_thread_id,
                      pending_issue_id, pending_thread_updated_at)
                 VALUES (1, 1, NOW(), 6, 10, 100, NOW());"#,
        )
        .await;
        let user = AuthenticatedUser::for_test(1);

        let tx = client.transaction().await.unwrap();
        let mutation = persist_reset(&tx, user, "reset-dice-clear-001")
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(mutation.die_after, 6);

        let untouched = client
            .query_one(
                "SELECT pending_thread_id,pending_issue_id,
                        (pending_thread_updated_at IS NOT NULL)
                 FROM sessions WHERE id=1",
                &[],
            )
            .await
            .unwrap();
        assert_eq!(untouched.get::<_, i32>(0), 10);
        assert_eq!(untouched.get::<_, Option<i32>>(1), Some(100));
        assert!(untouched.get::<_, bool>(2));
    }
}
