//! Route registration for the `global_cbl` family (#6288).
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`)
//! live together so adding or changing a route touches only this file; no
//! shared registry is edited.

use crate::global_cbl::api as global_cbl_api;
use crate::*;
use utoipa::OpenApi;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/globalCblDefinitions",
            get(global_cbl_api::list_global_cbl_definitions),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}",
            get(global_cbl_api::get_global_cbl_definition)
                .patch(global_cbl_api::edit_global_cbl_definition),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/reconciliation",
            get(global_cbl_api::get_global_cbl_definition_reconciliation),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions",
            post(global_cbl_api::adopt_global_cbl_definition),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}",
            delete(global_cbl_api::remove_global_cbl_adoption),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications",
            post(global_cbl_api::apply_global_cbl_participation),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        .route("/api/v2/globalCblDefinitions", get(native_dispatch.clone()))
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}",
            get(native_dispatch.clone()).patch(native_dispatch.clone()),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/reconciliation",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions",
            post(native_dispatch.clone()),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}",
            delete(native_dispatch.clone()),
        )
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/adoptions/{adoption_id}/readingPlans/{plan_id}/applications",
            post(native_dispatch),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    crate::global_cbl::api_docs::GlobalCblDefinitionsApi::openapi()
}

/// Mounted v2 paths owned here that intentionally stay out of the canonical v2
/// contract. Declared next to the handler so this slice changes only its own
/// file; `build.rs` aggregates the declarations.
#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &["/api/v2/globalCblDefinitions/{definition_id}/reconciliation"]
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    /// The Vercel entry has its own route table; prove every global CBL
    /// definition path reaches `native_dispatch` instead of the Rust JSON 404.
    #[tokio::test]
    async fn ingress_dispatches_every_global_cbl_path() {
        let router = ingress(Router::new(), || async { StatusCode::NO_CONTENT });
        for (method, uri) in [
            ("GET", "/api/v2/globalCblDefinitions"),
            ("GET", "/api/v2/globalCblDefinitions/7"),
            ("PATCH", "/api/v2/globalCblDefinitions/7"),
            ("GET", "/api/v2/globalCblDefinitions/7/reconciliation"),
            ("POST", "/api/v2/globalCblDefinitions/7/adoptions"),
            ("DELETE", "/api/v2/globalCblDefinitions/7/adoptions/11"),
            (
                "POST",
                "/api/v2/globalCblDefinitions/7/adoptions/11/readingPlans/13/applications",
            ),
        ] {
            let response = router
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method)
                        .uri(uri)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NO_CONTENT, "{method} {uri}");
        }
    }
}
