//! Route registration for the `metrics` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/metrics", get(metrics::get_metrics))
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::metrics::get_metrics_documentation,),
    components(schemas(crate::metrics::StartupMetricsResponse,))
)]
struct MetricsDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    <MetricsDoc as utoipa::OpenApi>::openapi()
}

/// Mounted v2 paths owned here that intentionally stay out of the canonical v2
/// contract. Declared next to the handler so this slice changes only its own
/// file; `build.rs` aggregates the declarations.
#[cfg(test)]
pub(crate) fn undocumented_v2_paths() -> &'static [&'static str] {
    &["/api/v2/analytics/metrics"]
}
