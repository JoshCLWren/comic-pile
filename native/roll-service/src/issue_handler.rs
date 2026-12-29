//! Native, authenticated PATCH /api/v2/issues/{issue_id}.
//! Manual completion validates ownership, not Reading List eligibility.
use crate::{
    auth::{AuthenticatedUser, VerifiedAccessClaims},
    db,
    dice_api::Pending,
    issue_service::{
        self, IssueCardsRequest, IssueCardsResponse, IssueReadRateRequest, IssueReadRateResponse,
    },
    request_phase::{timed, Phase},
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use std::sync::Arc;
use tokio_postgres::IsolationLevel;

/// Commit status, rating, history and frontier atomically.
#[utoipa::path(
    patch,
    path = "/api/v2/issues/{issue_id}",
    tag = "issues",
    operation_id = "issue_read_rate_documentation",
    params(("issue_id" = i32, Path, description = "Exact owned issue identifier")),
    request_body = IssueReadRateRequest,
    responses(
        (status = 200, description = "Reconciled issue and thread state", body = IssueReadRateResponse),
        (status = 404, description = "Issue not found for this reader"),
        (status = 409, description = "Idempotency key reused for a different action"),
        (status = 422, description = "Invalid status, rating or idempotency key")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn read_rate_issue(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    claims: VerifiedAccessClaims,
    Path(issue_id): Path<i32>,
    Json(request): Json<IssueReadRateRequest>,
) -> Result<Json<IssueReadRateResponse>, ApiError> {
    issue_service::validate(&request)?;
    let mut pending = Pending::new(db::checkout(&state).await?);
    let (mut result, committed_version) = {
        let begin = pending
            .connection()
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start();
        let tx = timed(Phase::Sql, begin).await.map_err(db::query_error)?;
        let write = issue_service::persist(&tx, user, issue_id, &request);
        let receipt = timed(Phase::Sql, write).await?;
        // The rating/read triggers bump the pool version while the issue row is
        // locked. Pair it with this commit before releasing the transaction.
        let committed_version =
            crate::roll_resources::pool_version::roll_pool_version_in_transaction(&tx, user.id())
                .await?;
        timed(Phase::Commit, tx.commit())
            .await
            .map_err(db::query_error)?;
        (receipt, committed_version)
    };
    issue_service::attach_last_read(&mut result);
    // The write has committed. Project on the same connection, so the save
    // needs no second pool checkout. A failed projection must not fail the
    // save; a partial response leaves the client to use its GET fallback.
    let connection = pending.into_connection();
    let projection = async {
        let version =
            crate::roll_resources::pool_version::roll_pool_version(&connection, user.id()).await?;
        let die = crate::roll_resources::mutation_projection::die_projection_on(
            &state, &claims, connection,
        )
        .await?;
        Ok::<_, ApiError>((die, version))
    };
    match projection.await {
        Ok((die, version)) if version == committed_version => {
            result.die_state = Some(die);
            result.pool_version = Some(version);
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(
                ?error,
                "Issue action committed but Roll projection unavailable"
            )
        }
    }
    Ok(Json(result))
}

/// Return one bounded owner-scoped card projection for the visible issue group.
#[utoipa::path(
    post,
    path = "/api/v2/issues/cards",
    tag = "issues",
    operation_id = "issue_cards_documentation",
    request_body = IssueCardsRequest,
    responses(
        (status = 200, description = "Owner-scoped cards in request order", body = IssueCardsResponse),
        (status = 422, description = "Invalid or unbounded issue id list")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn issue_cards(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<IssueCardsRequest>,
) -> Result<Json<IssueCardsResponse>, ApiError> {
    issue_service::validate_cards(&request)?;
    let connection = db::checkout(&state).await?;
    Ok(Json(
        issue_service::cards(&connection, user, &request.issue_ids).await?,
    ))
}

/// The direct issue resource operations, registered and documented from their
/// handlers (#6756).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(read_rate_issue))
        .routes(utoipa_axum::routes!(issue_cards))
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

    #[tokio::test]
    async fn issue_patch_checks_authentication_without_database_config_access() {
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
                    .method("PATCH")
                    .uri("/api/v2/issues/42")
                    .header("content-type", "application/json")
                    .header("cookie", "csrf_token=synthetic-test-csrf")
                    .header("x-csrf-token", "synthetic-test-csrf")
                    .body(Body::from(
                        r#"{"status":"read","idempotency_key":"test-issue-012345"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
