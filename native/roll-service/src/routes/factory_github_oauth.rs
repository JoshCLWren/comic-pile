//! Route registration for the `factory_github_oauth` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        .route(
            "/api/v2/factory/github/start",
            get(factory_github_oauth::start),
        )
        .route(
            "/api/v2/factory/github/callback",
            get(factory_github_oauth::callback),
        )
        .route(
            "/api/v2/factory/github/session",
            get(factory_github_oauth::session).options(factory_github_oauth::options),
        )
        .route(
            "/api/v2/factory/github/dispatch",
            post(factory_github_oauth::dispatch).options(factory_github_oauth::options),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::factory_github_oauth::FactoryGithubSessionResponse,
    crate::factory_github_oauth::FactoryGithubDispatchResponse,
    crate::factory_github_oauth::FactoryGithubCommandRequest,
)))]
struct FactoryGithubOauthDoc;

fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(crate::factory_github_oauth::start))
        .routes(utoipa_axum::routes!(crate::factory_github_oauth::callback))
        .routes(utoipa_axum::routes!(crate::factory_github_oauth::session))
        .routes(utoipa_axum::routes!(crate::factory_github_oauth::dispatch))
}

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6765): OAuth/dispatch operations are
    // registered from their served handlers. OPTIONS preflight routes remain
    // mounted but are not public API operations.
    let mut doc = contract_routes().into_openapi();
    doc = doc.merge_from(<FactoryGithubOauthDoc as utoipa::OpenApi>::openapi());
    doc
}
