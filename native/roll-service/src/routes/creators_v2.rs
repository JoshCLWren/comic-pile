//! Route registration for the `creators_v2` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #6267: bounded, reader-owned ambient cover scenes for sparse surfaces.
        .route(
            "/api/v2/creator-showcase",
            get(creator_showcase::creator_showcase),
        )
        // #5958: the three v1 creator aliases are retired; the v2 creator
        // resource family below is the only live surface.
        .route("/api/v2/creators", get(creators_v2::list_creators))
        .route(
            "/api/v2/creators/summaries",
            get(creators_v2::get_summaries),
        )
        .route("/api/v2/creators/compare", get(creators_v2::get_comparison))
        .route(
            "/api/v2/creators/discoveries",
            get(creators_v2::get_discoveries),
        )
        .route(
            "/api/v2/creators/team-chemistry",
            get(creators_v2::get_team_chemistry),
        )
        .route(
            "/api/v2/creators/{creator_key}",
            get(creators_v2::get_detail),
        )
        .route(
            "/api/v2/creators/{creator_key}/series/{series_key}/issues",
            get(creators_v2::get_series_issues),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/{metric_type}",
            get(creators_v2::get_metric_drilldown),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/rating-distribution/{rating_value}",
            get(creators_v2::get_rating_distribution_drilldown),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/role-stats/{role}",
            get(creators_v2::get_role_drilldown),
        )
        .route(
            "/api/v2/creators/{creator_key}/metrics/series-stats/{series_key}",
            get(creators_v2::get_series_drilldown),
        )
}

pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router
where
    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,
    T: 'static,
{
    router
        // #6267: ambient cover showcase uses the same native ingress.
        .route(
            "/api/v2/creator-showcase",
            get(native_dispatch.clone()),
        )
        // #4549: /api/v1/auth/* and /api/auth/* are retired. Do not register
        // them here: the Vercel fallback must answer 404 for those aliases.
        // #5958: the three v1 creator aliases are retired; the v2 creator
        // resource family below is the only live surface.
        .route("/api/v2/creators", get(native_dispatch.clone()))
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
