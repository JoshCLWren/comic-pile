//! Route registration for the `metrics` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.merge(metrics::contract_routes().split_for_parts().0)
}

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(crate::metrics::StartupMetricsResponse,)))]
struct MetricsDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6765, landed on main as #6979): the metrics
    // read registers from its served handler. The retired
    // `/api/v2/analytics/metrics` alias has no mount (inner fallback answers
    // the JSON 404, #6754), so this family declares no exemption for it.
    let mut doc = crate::metrics::contract_routes::<Arc<AppState>>().into_openapi();
    doc = doc.merge_from(<MetricsDoc as utoipa::OpenApi>::openapi());
    doc
}
