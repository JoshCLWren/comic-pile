//! Route registration for the `global_cbl` family (#6288).
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(
        crate::global_cbl::api::contract_routes()
            .split_for_parts()
            .0,
    )
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6760): the handlers own their documentation,
    // so this family registers the same contract it mounts. The `HTTPBearer`
    // scheme is declared by the canonical runtime contract this merges into.
    crate::global_cbl::api::contract_routes().into_openapi()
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
