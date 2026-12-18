//! Route registration for the `factory_github_oauth` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    let (contract, _) = factory_github_oauth::contract_routes().split_for_parts();
    router.merge(contract)
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::factory_github_oauth::FactoryGithubSessionResponse,
    crate::factory_github_oauth::FactoryGithubDispatchResponse,
    crate::factory_github_oauth::FactoryGithubCommandRequest,
)))]
struct FactoryGithubOauthDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6765): OAuth/dispatch operations are
    // registered from their served handlers. OPTIONS preflight routes remain
    // mounted but are not public API operations.
    let mut doc = factory_github_oauth::contract_routes().into_openapi();
    doc = doc.merge_from(<FactoryGithubOauthDoc as utoipa::OpenApi>::openapi());
    doc
}
