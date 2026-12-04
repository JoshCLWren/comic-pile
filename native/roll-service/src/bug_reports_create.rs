//! Create handling for the bug-report family (#5718, parent #4335).
//!
//! The bug-report family has exactly one operation: Create. This module owns
//! its orchestration and wire contracts, while [`crate::bug_reports`] keeps the
//! shared request validation, GitHub client and rate-limit persistence.
//!
//! * `POST /api/bug-reports/` and `POST /api/v1/bug-reports/` are the retained
//!   same-path Rust cutover of the retired Python handler (#4852). Their wire
//!   contract is frozen until authenticated production proof allows retirement.
//! * `POST /api/v2/bugReports` is the canonical AIP-133 Create (#5718) used by
//!   the browser. Both surfaces run the same validated submit flow, so
//!   diagnostic sanitization, ownership checks, rate limiting and the GitHub
//!   issue body cannot drift.
//!
//! The v2 response is an AIP-133 resource: `name` is `bugReports/<issue
//! number>`, `id` is the stable GitHub issue number, and `issue_url` is
//! retained for the feedback UI. No `Location` header is emitted because this
//! collection has no Get method, so no dereferenceable member URL exists.

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser,
    bug_reports::{
        github_settings, load_user, parse_request, production_issuer, submit_with_issuer,
        BugReportCreate, BugReportDiagnostics, BugReportError, BugReportResponse,
        DiagnosticError, DiagnosticPerformance, DiagnosticScreen, DiagnosticScroll,
        DiagnosticViewport, GithubIssuer, GithubSettings, ReportType, SubmitOutcome,
    },
    ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use std::sync::Arc;
use utoipa::OpenApi;

/// AIP-133 Create response for `POST /api/v2/bugReports` (#5718).
///
/// The created GitHub issue is the resource: `id` is its stable issue number
/// and `name` is the AIP-122 collection-qualified resource name. `issue_url`
/// remains on the wire so the feedback UI and downstream issue/email behavior
/// keep working unchanged.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BugReportV2Response {
    /// AIP-122 resource name, `bugReports/<issue number>`.
    pub name: String,
    /// Stable resource id: the GitHub issue number.
    pub id: String,
    /// HTML URL of the created GitHub issue (retained from the v1 contract).
    pub issue_url: String,
}

/// Derive the stable AIP-122 resource name and id from a GitHub issue URL.
///
/// GitHub issue HTML URLs end in `/issues/{number}`; that number is the stable
/// identifier for the created bug report. A payload without a numeric issue
/// segment is rejected as an invalid provider response so no fabricated
/// resource name is ever published.
fn issue_resource(issue_url: &str) -> Result<(String, String), BugReportError> {
    let segment = issue_url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("");
    if !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok((segment.to_string(), format!("bugReports/{segment}")))
    } else {
        Err(BugReportError::Api(ApiError::with_status(
            StatusCode::BAD_GATEWAY,
            "Failed to create GitHub issue: invalid provider payload".to_string(),
        )))
    }
}

/// Build the AIP-133 `201 Created` response for the v2 collection.
///
/// No `Location` header is emitted: this collection has no Get method, so a
/// dereferenceable member URL does not exist.
fn created_v2_response(issue_url: &str) -> Result<Response, BugReportError> {
    let (id, name) = issue_resource(issue_url)?;
    Ok((
        StatusCode::CREATED,
        Json(BugReportV2Response {
            name,
            id,
            issue_url: issue_url.to_string(),
        }),
    )
        .into_response())
}

/// Parse, validate shape and load the authenticated owner before any GitHub
/// work. Shared by the retained same-path handler and the canonical v2 Create
/// so diagnostic sanitization and ownership checks cannot drift between them.
async fn prepare_submission(
    state: &Arc<AppState>,
    body: &Bytes,
    user_id: i32,
) -> Result<(BugReportCreate, String, bool, GithubSettings), BugReportError> {
    let environment = state.environment;
    let request = parse_request(body).map_err(|e| e.sanitized_for(environment))?;
    let (username, is_admin) = load_user(state, user_id)
        .await
        .map_err(|e| BugReportError::from(e).sanitized_for(environment))?;
    Ok((request, username, is_admin, github_settings()))
}

/// Same create flow as the axum handler with an explicitly injected issuer.
///
/// Production [`create`] always passes the real HTTPS GitHub issuer. Tests
/// pass an in-process fake so no network request is ever made while still
/// exercising parsing, validation, rate limiting and transaction semantics.
pub(crate) async fn create_with_issuer(
    state: &Arc<AppState>,
    user_id: i32,
    body: Bytes,
    issuer: &GithubIssuer<'_>,
) -> Result<Response, BugReportError> {
    let (request, username, is_admin, settings) = prepare_submission(state, &body, user_id).await?;
    let outcome = submit_with_issuer(
        state, user_id, username, is_admin, request, settings, issuer,
    )
    .await
    .map_err(|e| e.sanitized_for(state.environment))?;
    match outcome {
        SubmitOutcome::RateLimited(response) => Ok(response),
        SubmitOutcome::Created(issue_url) => {
            Ok((StatusCode::CREATED, Json(BugReportResponse { issue_url })).into_response())
        }
    }
}

/// `POST /api/bug-reports/` and `POST /api/v1/bug-reports/`.
///
/// Wire parity with the retired Python `create_bug_report`: same method/path,
/// 201 on success, 422 validation, 503 unconfigured, 429 rate-limit with
/// headers, 502 GitHub failures. Validation detail arrays are exposed only in
/// non-production; production returns `{"detail":"Validation failed"}`.
pub async fn create(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Response, BugReportError> {
    let issuer = production_issuer(&state);
    create_with_issuer(&state, user.id(), body, &issuer).await
}

/// `POST /api/v2/bugReports` — AIP-133 standard Create for the bug-report
/// collection (#5718).
///
/// Shares the whole write path with the retained same-path handlers; only the
/// response shape differs. There is no trailing slash and no `:submit`
/// custom-method alias.
async fn create_v2_with_issuer(
    state: &Arc<AppState>,
    user_id: i32,
    body: Bytes,
    issuer: &GithubIssuer<'_>,
) -> Result<Response, BugReportError> {
    let (request, username, is_admin, settings) = prepare_submission(state, &body, user_id).await?;
    let outcome = submit_with_issuer(
        state, user_id, username, is_admin, request, settings, issuer,
    )
    .await
    .map_err(|e| e.sanitized_for(state.environment))?;
    match outcome {
        SubmitOutcome::RateLimited(response) => Ok(response),
        SubmitOutcome::Created(issue_url) => created_v2_response(&issue_url),
    }
}

/// Mounted handler for `POST /api/v2/bugReports`.
pub async fn create_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    body: Bytes,
) -> Result<Response, BugReportError> {
    let issuer = production_issuer(&state);
    create_v2_with_issuer(&state, user.id(), body, &issuer).await
}

/// Documentation-only operation for the mounted unversioned create.
#[utoipa::path(
    post,
    path = "/api/bug-reports/",
    tag = "bug-reports",
    request_body = BugReportCreate,
    responses(
        (status = 201, description = "GitHub issue created", body = BugReportResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid or blank title/description, or invalid diagnostics"),
        (status = 429, description = "Non-admin GitHub issue rate limit reached"),
        (status = 502, description = "GitHub issue creation failed"),
        (status = 503, description = "GitHub integration not configured")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn create_documentation() {}

/// Documentation-only operation for the mounted versioned create.
#[utoipa::path(
    post,
    path = "/api/v1/bug-reports/",
    tag = "bug-reports",
    request_body = BugReportCreate,
    responses(
        (status = 201, description = "GitHub issue created", body = BugReportResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid or blank title/description, or invalid diagnostics"),
        (status = 429, description = "Non-admin GitHub issue rate limit reached"),
        (status = 502, description = "GitHub issue creation failed"),
        (status = 503, description = "GitHub integration not configured")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn create_v1_documentation() {}

/// Documentation-only operation for the canonical AIP-133 Create (#5718).
#[utoipa::path(
    post,
    path = "/api/v2/bugReports",
    tag = "bug-reports",
    operation_id = "create_bug_report",
    request_body = BugReportCreate,
    responses(
        (status = 201, description = "Bug report created", body = BugReportV2Response),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid or blank title/description, or invalid diagnostics"),
        (status = 429, description = "Non-admin bug report rate limit reached"),
        (status = 502, description = "GitHub issue creation failed"),
        (status = 503, description = "GitHub integration not configured")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn create_v2_documentation() {}

/// OpenAPI document for the bug-report same-path surface.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create_documentation, create_v1_documentation),
    components(schemas(
        ReportType,
        DiagnosticScreen,
        DiagnosticViewport,
        DiagnosticScroll,
        DiagnosticPerformance,
        DiagnosticError,
        BugReportDiagnostics,
        BugReportCreate,
        BugReportResponse
    )),
    modifiers(&BugReportsSecurityAddon)
)]
pub struct BugReportsApi;

/// OpenAPI document for the canonical v2 bug-report collection. Kept separate
/// from [`BugReportsApi`] so the same-path v1/unversioned aliases never leak
/// into the deployed `/api/v2` contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create_v2_documentation),
    components(schemas(
        ReportType,
        DiagnosticScreen,
        DiagnosticViewport,
        DiagnosticScroll,
        DiagnosticPerformance,
        DiagnosticError,
        BugReportDiagnostics,
        BugReportCreate,
        BugReportV2Response
    )),
    modifiers(&BugReportsSecurityAddon)
)]
pub struct BugReportsV2Api;

/// Mergeable v2 contract consumed by the canonical native OpenAPI aggregate.
pub fn bug_reports_v2_openapi() -> utoipa::openapi::OpenApi {
    BugReportsV2Api::openapi()
}

struct BugReportsSecurityAddon;

impl utoipa::Modify for BugReportsSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bug_reports::tests::{IssuerProbe, TempGitHubEnv};
    use crate::bug_reports::GithubFuture;
    use std::sync::atomic::Ordering;

    #[test]
    fn bug_reports_openapi_covers_both_same_paths() {
        let document = serde_json::to_value(BugReportsApi::openapi()).expect("openapi");
        let paths = document["paths"].as_object().expect("paths");
        assert!(paths.contains_key("/api/bug-reports/"));
        assert!(paths.contains_key("/api/v1/bug-reports/"));
        for path in ["/api/bug-reports/", "/api/v1/bug-reports/"] {
            let operation = &document["paths"][path]["post"];
            assert!(operation["operationId"].is_string());
            assert!(operation["responses"]["201"].as_object().is_some());
            assert!(operation["security"].is_array());
        }
        assert!(document["components"]["schemas"]["BugReportCreate"].is_object());
        assert!(document["components"]["schemas"]["BugReportResponse"].is_object());
    }

    #[test]
    fn v2_create_uses_stable_aip_122_resource_name_and_id() {
        let response = created_v2_response("https://github.com/acme/repo/issues/98765")
            .expect("a GitHub issue URL carries a stable numeric id");
        assert_eq!(response.status(), StatusCode::CREATED);
        assert!(
            response.headers().get("Location").is_none(),
            "no Get method exists, so no dereferenceable Location is published"
        );
        assert_eq!(
            issue_resource("https://github.com/acme/repo/issues/98765").unwrap(),
            ("98765".to_string(), "bugReports/98765".to_string())
        );
    }

    #[test]
    fn v2_create_rejects_url_without_stable_issue_id() {
        let error = created_v2_response("https://github.com/acme/repo/issues/not-a-number")
            .expect_err("a non-numeric issue segment cannot name a stable resource");
        assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    }

    #[test]
    fn v2_openapi_declares_standard_create_only() {
        let document = serde_json::to_value(BugReportsV2Api::openapi()).expect("v2 openapi");
        let paths = document["paths"].as_object().expect("paths");
        assert_eq!(paths.len(), 1, "v2 contract must not republish v1 aliases");
        let operation = &document["paths"]["/api/v2/bugReports"]["post"];
        assert_eq!(operation["operationId"], "create_bug_report");
        assert!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"]
                .as_str()
                .is_some_and(|reference| reference.ends_with("/BugReportCreate"))
        );
        assert_eq!(
            operation["responses"]["201"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/BugReportV2Response"
        );
        assert!(operation["security"].is_array());
        let schema = &document["components"]["schemas"]["BugReportV2Response"];
        for field in ["name", "id", "issue_url"] {
            assert!(schema["properties"][field].is_object(), "missing {field}");
        }
    }

    /// The canonical v2 Create shares the same submit flow but returns an
    /// AIP-133 resource with a stable `name`/`id` and no `Location` header.
    #[tokio::test]
    async fn v2_create_returns_stable_resource_in_disposable_postgres() {
        use crate::{db, test_support};

        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username, is_admin) VALUES (1103, 'bug-reports-v2-test', false);",
            )
            .await
            .expect("seed v2 bug reports user");
        drop(connection);

        let _env = TempGitHubEnv::install();
        let response = create_v2_with_issuer(
            &state,
            1103,
            Bytes::from(r#"{"title":"Bug","description":"Details"}"#),
            &|_: GithubSettings, _: String, _: String, _: Vec<String>| -> GithubFuture {
                Box::pin(async {
                    Ok("https://github.com/comic-pile-test/synthetic/issues/314".to_string())
                })
            },
        )
        .await
        .expect("v2 create must succeed through the shared flow");
        assert_eq!(response.status(), StatusCode::CREATED);
        assert!(response.headers().get("Location").is_none());
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("read v2 response body");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({
                "name": "bugReports/314",
                "id": "314",
                "issue_url": "https://github.com/comic-pile-test/synthetic/issues/314",
            })
        );

        let connection = db::checkout(&state).await.expect("verify connection");
        let consumed: i64 = connection
            .query_one(
                "SELECT count(*) FROM github_issue_submission_limits WHERE user_id = $1 AND last_submitted_at IS NOT NULL",
                &[&1103],
            )
            .await
            .expect("verify claim committed")
            .get(0);
        assert_eq!(consumed, 1, "a successful v2 create consumes the allowance");
    }

    #[tokio::test]
    async fn v2_create_enforces_rate_limit_in_disposable_postgres() {
        use crate::{db, test_support};
        use axum::body::to_bytes;

        let state = test_support::test_state(2)
            .await
            .expect("RUST_ROLL_TEST_DATABASE_URL is required");
        let _guard = test_support::reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("fixture connection");
        connection
            .batch_execute(
                "INSERT INTO users (id, username, is_admin) VALUES (1104, 'bug-reports-v2-limit-test', false); \
                 INSERT INTO github_issue_submission_limits (user_id, last_submitted_at) VALUES (1104, now());",
            )
            .await
            .expect("seed v2 rate-limit user");
        drop(connection);

        let _env = TempGitHubEnv::install();
        let probe = IssuerProbe::new();
        let response = create_v2_with_issuer(
            &state,
            1104,
            Bytes::from(r#"{"title":"Bug","description":"Details"}"#),
            &probe.issuer("the rate-limited request must not reach GitHub"),
        )
        .await
        .expect("the rate limit is a successful HTTP response, not a handler error");
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(response.headers().get("Retry-After").is_some());
        assert!(response.headers().get("X-RateLimit-Reset").is_some());
        assert_eq!(
            probe.calls.load(Ordering::SeqCst),
            0,
            "no issuer call is made"
        );

        let bytes = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("read rate-limit body");
        let payload: serde_json::Value =
            serde_json::from_slice(&bytes).expect("rate-limit body is JSON");
        assert!(
            payload["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("one GitHub issue per hour")),
            "{payload}"
        );
    }
}
