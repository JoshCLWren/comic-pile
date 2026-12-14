//! Route registration for the `metrics` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router.route("/api/metrics", get(metrics::get_metrics))
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router.route("/api/v2/analytics/metrics", get(native_dispatch.clone()))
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
