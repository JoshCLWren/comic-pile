//! Route registration for the `creators_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

use crate::*;

pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // #5958: the three v1 creator aliases are retired; the v2 creator
        // resource family below is the only live surface.
        .route("/api/v2/creators", get(creators_v2::list_creators))
        .route(
            "/api/v2/creators/showcase",
            get(creators_v2::showcase::get_showcase),
        )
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
