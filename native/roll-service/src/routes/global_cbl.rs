//! Route registration for the `global_cbl` family (#6288).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .merge(
            crate::global_cbl::api::contract_routes()
                .split_for_parts()
                .0,
        )
        // #6293: the reconciliation read is intentionally left out of the
        // canonical v2 contract, so it is mounted directly next to its handler
        // instead of through `contract_routes`.
        .route(
            "/api/v2/globalCblDefinitions/{definition_id}/reconciliation",
            get(crate::global_cbl::api::get_global_cbl_definition_reconciliation),
        )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6760): the handlers own their documentation,
    // so this family registers the same contract it mounts. The reconciliation
    // read stays out of the canonical contract; the `HTTPBearer` scheme is
    // declared by the canonical runtime contract this merges into.
    crate::global_cbl::api::contract_routes().into_openapi()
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
        let router = ingress::ingress_app_with_dispatch(
            ingress::BuildInfo {
                revision: "test",
                compiler: "test",
                lock_sha256: "test",
                package: "comicpile-roll-service",
                version: "test",
            },
            || async { StatusCode::NO_CONTENT },
        );
        for (method, uri) in [
            ("GET", "/api/v2/globalCblDefinitions"),
            ("GET", "/api/v2/globalCblDefinitions/7"),
            ("PATCH", "/api/v2/globalCblDefinitions/7"),
            ("GET", "/api/v2/globalCblDefinitions/7/reconciliation"),
            ("POST", "/api/v2/globalCblDefinitions/7/adoptions"),
            ("DELETE", "/api/v2/globalCblDefinitions/7/adoptions/11"),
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
