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
//! It delegates to the owner-scoped derivation in `thread_ordering`; #5979
//! retired the v1 `.../connected` transport while keeping that single
//! projection.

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

/// Dispatch `POST /api/v2/threads/{thread_id}:{action}` operations.
///
/// Unknown actions (and a bare `POST /api/v2/threads/{id}`) are a JSON 404,
/// exactly like any other unrouted path.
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
/// Canonical AIP-122 spelling of the retired v1 `.../connected` read (#5979).
/// It delegates to the same owner-scoped derivation, preserving the frozen
/// relationship direction, dependency id, issue number and circularity.
pub async fn get_thread_connections_v2(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    thread_id: Result<Path<String>, PathRejection>,
) -> Result<Json<ThreadConnectedResponse>, ApiError> {
    let thread_id = crate::thread_ordering::parse_thread_id(thread_id)?;
    let response =
        crate::thread_ordering::thread_connections(state.as_ref(), user, thread_id).await?;
    Ok(Json(response))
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

    let id = thread_lifecycle::reactivate_once(
        state,
        user,
        thread_id.unwrap_or_default(),
        issues_to_add.unwrap_or_default(),
    )
    .await?;
    thread_lifecycle::respond_thread(state, user, id, StatusCode::OK).await
}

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
        (status = 400, description = "Thread is not completed"),
        (status = 404, description = "Thread not found for this reader"),
        (status = 422, description = "Validation failed"),
    ),
    params(
        ("thread_id" = i32, Path, description = "Identifier of the completed thread to reactivate"),
    ),
)]
pub fn reactivate_thread_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v2/threads/{thread_id}/connections",
    tag = "dependencies",
    operation_id = "list_thread_connections",
    description = "List the authenticated reader's related threads derived from reader-authored issue dependencies, with relationship type, dependency id, issue number and circularity. A foreign or unknown thread is a 404.",
    responses(
        (status = 200, description = "Related threads connected through dependencies", body = ThreadConnectedResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Thread not found"),
        (status = 422, description = "Request validation failed"),
        (status = 503, description = "Database temporarily unavailable"),
    ),
    params(
        ("thread_id" = i32, Path, description = "Identifier of the owned thread whose connections to list"),
    ),
    security(("HTTPBearer" = [])),
)]
pub fn thread_connections_documentation() {}

/// Domain OpenAPI surface for canonical v2 Thread operations.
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
    paths(reactivate_thread_documentation, thread_connections_documentation),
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
        assert_eq!(credits["items"]["type"], "object");
    }

    /// #5977: the canonical related-thread read is an AIP-122 nested
    /// collection on the Thread resource. It publishes the frozen connection
    /// DTOs in the v2 runtime contract; #5979 removed the v1 alias entirely.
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
            "the retained v1 alias must not be published in the canonical v2 contract"
        );

        // The same-path document keeps the canonical v2 connections operation;
        // #5979 removed the v1 `connected` alias. No v1 `connections` spelling
        // is introduced.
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
            paths.get("/api/v1/threads/{thread_id}/connected").is_none(),
            "the retired v1 connected alias must not be in the same-path contract"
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
}
