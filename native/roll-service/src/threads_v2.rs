//! Canonical v2 Thread custom methods (#5932, part of #5704).
//!
//! The completed-thread "Add Back to Queue" action is a deliberate, rare
//! mutation that creates new unread issues, so it is modelled as an AIP-136
//! custom method on the Thread resource:
//!
//! * `POST /api/v2/threads/{thread_id}:reactivate` with `{issues_to_add}`
//!
//! It is **not** a status `PATCH`. The legacy
//! `POST /api/v1/threads/reactivate` URL was retired in #5934 and now returns
//! the native JSON 404. The thread id comes from the resource path; the only
//! body field is the bounded number of new unread issues. Validation, the
//! per-reader queue advisory lock, the set-based issue insert and the wire
//! response live in `thread_lifecycle`, so the retired v1 URL and this one
//! shared identical behavior while both existed. Every statement is scoped to
//! the authenticated reader; a foreign or missing thread is a 404.
//!
//! axum/matchit cannot express a `{thread_id}:{action}` segment, so
//! [`post_thread_v2_action`] is mounted on `/api/v2/threads/{thread_id}` and
//! dispatches on the colon suffix, mirroring the v1 thread-action dispatcher.
//!
//! The canonical related-thread collection read
//! `GET /api/v2/threads/{thread_id}/connections` (#5977) lives here as well.
//! It delegates to the shared owner-scoped derivation in `thread_ordering`;
//! the v1 `.../connected` spelling retired in #5979.

#![forbid(unsafe_code)]

use crate::{
    auth::AuthenticatedUser,
    thread_lifecycle::{self, HandlerResult},
    thread_ordering::ThreadConnectedResponse,
    thread_validation::{int_field, parse_body, path_int, require_object, Bounds, Check},
    ApiError, AppState,
};
use axum::{
    body::Bytes,
    extract::{rejection::PathRejection, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::Value;
use std::sync::Arc;
use utoipa::OpenApi;

/// Body of `POST /api/v2/threads/{thread_id}:reactivate`.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct ReactivateThreadRequest {
    /// Number of new unread issues to create for the completed series.
    #[schema(minimum = 1, maximum = 10_000)]
    pub issues_to_add: i32,
}

/// Reactivate a completed thread with new unread issues.
///
/// Serves `POST /api/v2/threads/{thread_id}:{action}` and dispatches on the
/// suffix; `:reactivate` is the only action. Unknown actions (and a bare
/// `POST /api/v2/threads/{id}`) are a JSON 404, exactly like any other
/// unrouted path.
#[utoipa::path(
    post,
    path = "/api/v2/threads/{thread_id}:reactivate",
    tag = "threads",
    operation_id = "reactivate_thread_v2",
    request_body = ReactivateThreadRequest,
    responses(
        // Reference the canonical typed `ThreadResponse` from the thread issue
        // family. The lifecycle DTO derives the same component name from a raw
        // `serde_json::Value`, which would emit `{}` for
        // `manual_creator_credits` and erase the frozen array-of-objects wire
        // type from the generated client (#5932 critical contract detail).
        (status = 200, description = "Completed thread reactivated with the requested unread issues", body = crate::thread_issues::ThreadResponse),
        (status = 400, description = "Thread is not completed, or the path is malformed", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Thread not found for this reader, or an unknown custom method", body = crate::ErrorBody<'static>),
        (status = 422, description = "Validation failed", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>),
    ),
    params(
        ("thread_id" = i32, Path, description = "Identifier of the completed thread to reactivate"),
    ),
    security(("HTTPBearer" = [])),
)]
pub async fn post_thread_v2_action(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    segment: Result<Path<String>, PathRejection>,
    body: Bytes,
) -> Response {
    let Path(segment) = match segment {
        Ok(path) => path,
        Err(_) => return ApiError::BadRequest("Validation failed".to_string()).into_response(),
    };
    match segment.split_once(':') {
        Some((raw_id, "reactivate")) => reactivate_thread(&state, user, raw_id, &body)
            .await
            .into_response(),
        _ => ApiError::NotFound("Not Found".to_string()).into_response(),
    }
}

/// Serve `GET /api/v2/threads/{thread_id}/connections` (#5977).
///
/// Canonical AIP-122 spelling of the related-thread read. It delegates to the
/// shared owner-scoped derivation, so the response keeps the frozen
/// relationship direction, dependency id, issue number and circularity.
#[utoipa::path(
    get,
    path = "/api/v2/threads/{thread_id}/connections",
    tag = "dependencies",
    operation_id = "list_thread_connections",
    description = "List the authenticated reader's related threads derived from reader-authored issue dependencies, with relationship type, dependency id, issue number and circularity. A foreign or unknown thread is a 404.",
    responses(
        (status = 200, description = "Related threads connected through dependencies", body = ThreadConnectedResponse),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>),
        (status = 404, description = "Thread not found", body = crate::ErrorBody<'static>),
        (status = 422, description = "Thread id is not an integer", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable", body = crate::ErrorBody<'static>),
    ),
    params(
        ("thread_id" = i32, Path, description = "Identifier of the owned thread whose connections to list"),
    ),
    security(("HTTPBearer" = [])),
)]
pub async fn get_thread_connections_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    thread_id: Result<Path<String>, PathRejection>,
) -> Result<Json<ThreadConnectedResponse>, ApiError> {
    crate::thread_ordering::get_thread_connected_threads(State(state), user, thread_id).await
}

/// `POST /api/v2/threads/{thread_id}:reactivate`.
///
/// Validation precedes every database write: a non-positive or unbounded count
/// is a 422 and cannot bump queue positions or insert issue rows.
async fn reactivate_thread(
    state: &AppState,
    user: AuthenticatedUser,
    raw_id: &str,
    body: &[u8],
) -> HandlerResult {
    let map = require_object(parse_body(body)?)?;
    let raw_body = Value::Object(map.clone());
    let mut check = Check::default();
    let thread_id = path_int(&mut check, "thread_id", raw_id);
    let thread_id = thread_lifecycle::to_i32(&mut check, &["path", "thread_id"], thread_id);
    let issues_to_add = int_field(
        &mut check,
        &["body", "issues_to_add"],
        map.get("issues_to_add"),
        Bounds {
            gt: Some(0),
            le: Some(thread_lifecycle::MAX_ISSUES_TO_ADD),
            ..Bounds::default()
        },
        false,
        true,
    );
    let issues_to_add =
        thread_lifecycle::to_i32(&mut check, &["body", "issues_to_add"], issues_to_add);
    check.finish(raw_body)?;

    let (id, eligible) = thread_lifecycle::reactivate_once(
        state,
        user,
        thread_id.unwrap_or_default(),
        issues_to_add.unwrap_or_default(),
    )
    .await?;
    thread_lifecycle::respond_thread(state, user, id, StatusCode::OK, Some(eligible)).await
}

/// Domain OpenAPI surface for the `:reactivate` custom method.
///
/// The operation is documented on `post_thread_v2_action`, the handler that
/// serves it. Axum cannot route a capture followed by a literal `:` suffix in
/// one segment, so the handler stays mounted on `/api/v2/threads/{thread_id}`
/// (shared with PATCH) and dispatches on the suffix; that is why this path is
/// registered here rather than through `contract_routes()`.
///
/// `canonical_openapi` merges this document before `ThreadsApi` so the typed
/// `ThreadResponse` it references is the first registration of that component
/// name; the lifecycle module's raw-`Value` ToSchema emission under the same
/// name is then dropped by the merge and cannot erase the frozen
/// array-of-objects `manual_creator_credits` wire type (#5932).
#[derive(utoipa::OpenApi)]
#[openapi(
    info(
        title = "ComicPile native v2 Thread operations",
        version = "2.0.0",
        description = "Generated contract for canonical v2 Thread operations, including AIP-136 custom methods and the related-thread collection read."
    ),
    paths(post_thread_v2_action),
    components(schemas(
        ReactivateThreadRequest,
        ThreadConnectedResponse,
        crate::thread_ordering::ConnectedThreadInfo,
    )),
    modifiers(&ThreadsV2SecurityAddon)
)]
pub struct ThreadsV2Api;

struct ThreadsV2SecurityAddon;

impl utoipa::Modify for ThreadsV2SecurityAddon {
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

/// The related-thread read, registered and documented from its handler (#6756).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(get_thread_connections_v2))
}

/// Emit the v2 Thread custom-method domain contract.
pub fn threads_v2_openapi() -> utoipa::openapi::OpenApi {
    ThreadsV2Api::openapi()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactivate_custom_method_is_in_domain_contract() {
        let document = serde_json::to_value(threads_v2_openapi()).expect("v2 threads OpenAPI");
        let operation = &document["paths"]["/api/v2/threads/{thread_id}:reactivate"]["post"];
        assert_eq!(operation["operationId"], "reactivate_thread_v2");
        assert!(operation["responses"]["200"].is_object());
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadResponse"
        );
        assert!(document["components"]["schemas"]["ReactivateThreadRequest"].is_object());
        // The canonical component keeps the frozen Python field type: an array
        // of creator-credit objects, never an untyped `{}` schema.
        let credits = &document["components"]["schemas"]["ThreadResponse"]["properties"]
            ["manual_creator_credits"];
        assert_eq!(credits["type"], "array");
        assert!(credits["items"].is_object());
    }

    /// #5932: the AIP-136 reactivation custom method is a first-class v2
    /// operation in the canonical runtime contract, and merging its domain
    /// document must not overwrite the typed `ThreadResponse` with the
    /// lifecycle module's raw-`Value` ToSchema emission:
    /// `manual_creator_credits` stays an array of objects.
    #[test]
    fn thread_reactivate_custom_method_is_in_runtime_contract() {
        let doc = serde_json::to_value(crate::openapi::canonical_openapi())
            .expect("canonical OpenAPI document");
        let operation = &doc["paths"]["/api/v2/threads/{thread_id}:reactivate"]["post"];
        assert_eq!(operation["operationId"], "reactivate_thread_v2");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ReactivateThreadRequest"
        );
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadResponse"
        );
        assert!(doc["components"]["schemas"]["ReactivateThreadRequest"].is_object());
        let credits =
            &doc["components"]["schemas"]["ThreadResponse"]["properties"]["manual_creator_credits"];
        assert_eq!(
            credits["type"], "array",
            "credits must stay an array: {credits:?}"
        );
        assert_eq!(
            credits["items"]["$ref"], "#/components/schemas/ManualCreatorCredit",
            "credits must stay typed, not a raw-Value object: {credits:?}"
        );
    }

    /// #5977/#5979: the canonical related-thread read is an AIP-122 nested
    /// collection on the Thread resource. It publishes the frozen connection
    /// DTOs in the v2 runtime contract and the retired v1 alias stays out.
    #[test]
    fn thread_connections_is_in_runtime_contract() {
        let doc = serde_json::to_value(crate::openapi::canonical_openapi())
            .expect("canonical OpenAPI document");
        let operation = &doc["paths"]["/api/v2/threads/{thread_id}/connections"]["get"];
        assert_eq!(operation["operationId"], "list_thread_connections");
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadConnectedResponse"
        );
        for schema in ["ThreadConnectedResponse", "ConnectedThreadInfo"] {
            assert!(
                doc["components"]["schemas"][schema].is_object(),
                "missing {schema} in v2 contract"
            );
        }
        assert!(
            doc["paths"]["/api/v1/threads/{thread_id}/connected"].is_null(),
            "the retired v1 alias must not be published in the canonical v2 contract"
        );

        // The same-path document publishes the canonical v2 connections
        // operation. The v1 `connected` alias retired in #5979, and no v1
        // `connections` spelling is introduced.
        let same_path = serde_json::to_value(crate::same_path_openapi::same_path_openapi())
            .expect("same-path OpenAPI document");
        let paths = same_path["paths"].as_object().expect("paths");
        let connections = &paths["/api/v2/threads/{thread_id}/connections"]["get"];
        assert_eq!(connections["operationId"], "list_thread_connections");
        assert_eq!(
            connections["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadConnectedResponse"
        );
        for error in ["401", "404", "422", "503"] {
            assert!(
                connections["responses"][error].is_object(),
                "v2 connections must document {error}"
            );
        }
        assert!(
            !paths.contains_key("/api/v1/threads/{thread_id}/connected"),
            "the retired v1 connected alias must not be published"
        );
        assert!(
            !paths.contains_key("/api/v1/threads/{thread_id}/connections"),
            "no v1 connections alias may be published"
        );
        let info = &same_path["components"]["schemas"]["ConnectedThreadInfo"]["properties"];
        for field in [
            "thread_id",
            "title",
            "connection_type",
            "dependency_id",
            "issue_number",
            "is_circular",
        ] {
            assert!(
                info[field].is_object(),
                "ConnectedThreadInfo must expose {field} on the wire"
            );
        }
    }

    /// #6756: both v2 thread reads are registered from their handlers, and
    /// every error they answer names the JSON error body.
    #[test]
    fn thread_reads_are_registered_from_their_handlers() {
        for (document, path, operation_id) in [
            (
                contract_routes().into_openapi(),
                "/api/v2/threads/{thread_id}/connections",
                "list_thread_connections",
            ),
            (
                crate::thread_ordering::contract_routes().into_openapi(),
                "/api/v2/threads/{thread_id}/readingOrders",
                "list_thread_reading_orders",
            ),
        ] {
            let document = serde_json::to_value(document).expect("contract");
            let paths = document["paths"].as_object().expect("paths");
            assert_eq!(paths.len(), 1, "{path}: only the declared read");
            let operation = &document["paths"][path]["get"];
            assert_eq!(operation["operationId"], operation_id);
            assert_eq!(
                operation["security"][0]["HTTPBearer"],
                serde_json::json!([])
            );
            for (status, response) in operation["responses"].as_object().expect("responses") {
                if status.starts_with('2') {
                    continue;
                }
                assert_eq!(
                    response["content"]["application/json"]["schema"]["$ref"],
                    "#/components/schemas/ErrorBody",
                    "{path} {status}"
                );
            }
        }
    }
}
