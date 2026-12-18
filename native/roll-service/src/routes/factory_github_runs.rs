//! Route registration for the `factory_github_runs` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    let (contract, _) = factory_github_runs::contract_routes().split_for_parts();
    router.merge(contract).route(
        "/api/v2/factory/github/runs/{run_id}",
        get(factory_github_runs::run).options(factory_github_oauth::options),
    )
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(crate::factory_github_runs::FactoryRunResponse)))]
struct FactoryGithubRunsDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6765): the operator run read is registered
    // from its served handler. OPTIONS stays mounted for CORS preflight but is
    // not a public API operation.
    let mut doc = crate::factory_github_runs::contract_routes().into_openapi();
    doc = doc.merge_from(<FactoryGithubRunsDoc as utoipa::OpenApi>::openapi());
    doc
}
