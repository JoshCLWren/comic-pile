//! Route registration for the `reading_list` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the test-only backdate route is retired; no product v2
        // successor exists and no shipped caller uses it.
        .merge(reading_list::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/reading-lists/{list_id}/sharedDefinition",
            get(crate::global_cbl::api::get_reading_list_shared_definition),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonment-previews",
            post(reading_abandonment::preview_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments",
            get(reading_abandonment::list_abandonments)
                .post(reading_abandonment::commit_abandonment),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments/{operation_id}",
            delete(reading_abandonment::restore_abandonment),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/reading-lists", get(native_dispatch.clone()))
        .route("/api/v2/reading-lists", post(native_dispatch.clone()))
        .route(
            "/api/v2/reading-lists/memberships:check",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            put(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reader",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/sharedDefinition",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonment-previews",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments",
            get(native_dispatch.clone()).post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/abandonments/{operation_id}",
            delete(native_dispatch),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    /// The Vercel entry has its own route table; prove the exact-ID shared
    /// lookup reaches `native_dispatch` instead of the Rust JSON 404 (#6943).
    #[tokio::test]
    async fn ingress_dispatches_shared_definition_lookup() {
        let router = ingress(Router::new(), || async { StatusCode::NO_CONTENT });
        let response = router
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri("/api/v2/reading-lists/7/sharedDefinition")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        crate::reading_abandonment::preview_reading_list_abandonment_documentation,
        crate::reading_abandonment::commit_reading_list_abandonment_documentation,
        crate::reading_abandonment::list_reading_list_abandonments_documentation,
        crate::reading_abandonment::restore_reading_list_abandonment_documentation,
    ),
    components(schemas(
        crate::reading_abandonment::AbandonmentRequest,
        crate::reading_abandonment::SharedCommitment,
        crate::reading_abandonment::AffectedList,
        crate::reading_abandonment::AbandonmentSeriesPreview,
        crate::reading_abandonment::AbandonmentPreview,
        crate::reading_abandonment::AbandonmentOperation,
        crate::reading_abandonment::AbandonmentOperationList,
    ))
)]
struct ReadingListAbandonmentDoc;

/// Wire DTO serialized inside predecessor-confirmation error values; no
/// handler annotation references it directly, so the schema is registered
/// explicitly (as the former central list did) for the frontend types that
/// derive from it.
#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(crate::reading_list::ReadingListPredecessorChange,)))]
struct ReadingListPredecessorChangeDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6759, landed on main as #6989): the Reading
    // List handlers own their documentation, including the memberships
    // check, so this family registers the same contract it mounts. The
    // abandonment operations keep their documentation operations.
    let mut doc = crate::reading_list::contract_routes().into_openapi();
    doc = doc.merge_from(<ReadingListAbandonmentDoc as utoipa::OpenApi>::openapi());
    doc = doc.merge_from(<ReadingListPredecessorChangeDoc as utoipa::OpenApi>::openapi());
    doc
}
