//! Route registration for the `creators_v2` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    // #5958: the three v1 creator aliases are retired; the v2 creator
    // resource family is the only live surface. Every creators operation but
    // the showcase is registered from its handler (#6763).
    router
        .merge(creators_v2::contract_routes().split_for_parts().0)
        .route(
            "/api/v2/creators/showcase",
            get(creators_v2::showcase::get_showcase),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #4549: /api/v1/auth/* and /api/auth/* are retired. Do not register
        // them here: the Vercel fallback must answer 404 for those aliases.
        // #5958: the three v1 creator aliases are retired; the v2 creator
        // resource family below is the only live surface.
        .route("/api/v2/creators", get(native_dispatch.clone()))
        .route("/api/v2/creators/showcase", get(native_dispatch.clone()))
        .route("/api/v2/creators/summaries", get(native_dispatch.clone()))
        .route("/api/v2/creators/compare", get(native_dispatch.clone()))
        .route("/api/v2/creators/discoveries", get(native_dispatch.clone()))
        .route(
            "/api/v2/creators/team-chemistry",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}/series/{series_key}/issues",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/{metric_type}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/rating-distribution/{rating_value}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/role-stats/{role}",
            get(native_dispatch.clone()),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/series-stats/{series_key}",
            get(native_dispatch.clone()),
        )
}

#[derive(utoipa::OpenApi)]
#[openapi(
    paths(crate::creators_v2::showcase::showcase_documentation,),
    components(schemas(
        crate::creators_v2::showcase::CreatorShowcaseFallback,
        crate::creators_v2::showcase::CreatorShowcaseIssue,
        crate::creators_v2::showcase::CreatorShowcaseResponse,
        crate::creators_v2::showcase::CreatorShowcaseScene,
    ))
)]
struct CreatorsV2ShowcaseDoc;

pub(crate) fn openapi() -> utoipa::openapi::OpenApi {
    // Handler-derived contract (#6763): every creators operation but the
    // showcase registers from its handler; the showcase keeps its
    // documentation operation and schemas.
    let mut doc = crate::creators_v2::contract_routes().into_openapi();
    doc = doc.merge_from(<CreatorsV2ShowcaseDoc as utoipa::OpenApi>::openapi());
    doc
}
