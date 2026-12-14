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
        .route(
            "/api/v2/reading-lists",
            get(reading_list_summary::list_reading_lists),
        )
        .route(
            "/api/v2/reading-lists",
            post(reading_list::create_reading_list),
        )
        .route(
            "/api/v2/reading-lists/memberships:check",
            post(reading_list::check_thread_memberships),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            get(reading_list::get_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            put(reading_list::update_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}",
            delete(reading_list::delete_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/reader",
            get(reading_list::read_reading_list),
        )
        .route(
            "/api/v2/reading-lists/{list_id}/sharedDefinition",
            get(crate::global_cbl::api::get_reading_list_shared_definition),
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
            get(native_dispatch),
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
        crate::reading_list::get_reading_list_documentation,
        crate::reading_list::create_reading_list_documentation,
        crate::reading_list::delete_reading_list_documentation,
        crate::reading_list::update_reading_list_documentation,
        crate::reading_list::read_reading_list_documentation,
    ),
    components(schemas(
        crate::reading_list::ReadingListEntryIntent,
        crate::reading_list::ReadingListEntry,
        crate::reading_list::ReadingList,
        crate::reading_list::ReadingListDependency,
        crate::reading_list::ReadingListBlockerExplanation,
        crate::reading_list::ReadingListReaderEntry,
        crate::reading_list::ReadingListReader,
        crate::reading_list::ReadingListWrite,
        crate::reading_list::ReadingListPredecessorChange,
    ))
)]
struct ReadingListDoc;

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::reading_list_summary::list_reading_lists_documentation,),
    components(schemas(crate::reading_list_summary::ReadingListSummary,))
)]
struct ReadingListSummaryDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = <ReadingListDoc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(<ReadingListSummaryDoc as utoipa::OpenApi>::openapi());
    doc
}

/// Mounted v2 paths owned here that intentionally stay out of the canonical v2
/// contract. Declared next to the handler so this slice changes only its own
/// file; `build.rs` aggregates the declarations.
#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &["/api/v2/reading-lists/memberships:check"]
}
