//! Route registration for the `health` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #6765: the bare `/health` closure was undocumented in the v2 contract
    // and production already answers it 404 (vercel.json). The public probe
    // is only the handler-registered `/api/v2/health`.
    router.merge(health::contract_routes().split_for_parts().0)
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
    crate::health::HealthResponse,
    crate::health::HealthBuild,
    crate::health::HealthProcess,
)))]
struct HealthDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6765): the public liveness read is
    // registered from its served handler. The schema doc keeps the build and
    // process shapes published explicitly.
    let mut doc = crate::health::contract_routes::<Arc<AppState>>().into_openapi();
    doc = doc.merge_from(<HealthDoc as utoipa::OpenApi>::openapi());
    doc
}
