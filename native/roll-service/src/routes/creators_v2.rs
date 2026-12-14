//! Route registration for the `creators_v2` family.
//!
//! The inner router (`mount`) and the Vercel ingress allowlist (`ingress`) live
//! together so adding or changing a route touches only this file; no shared
//! registry is edited.

use crate::*;
use utoipa::OpenApi;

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
    paths(
        crate::creators_v2::list_documentation,
        crate::creators_v2::summaries_documentation,
        crate::creators_v2::compare_documentation,
        crate::creators_v2::discoveries_documentation,
        crate::creators_v2::team_chemistry_documentation,
        crate::creators_v2::detail_documentation,
        crate::creators_v2::series_issues_documentation,
        crate::creators_v2::metric_documentation,
        crate::creators_v2::rating_distribution_documentation,
        crate::creators_v2::role_documentation,
        crate::creators_v2::series_documentation,
    ),
    components(schemas(
        crate::creators_v2::CreatorSummaryCoverage,
        crate::creators_v2::CreatorSummaryItem,
        crate::creators_v2::CreatorSummariesResponse,
        crate::creators_v2::CreatorListItem,
        crate::creators_v2::CreatorListResponse,
        crate::creators_v2::CreatorRoleStat,
        crate::creators_v2::CreatorIssueRow,
        crate::creators_v2::CreatorRatingBucket,
        crate::creators_v2::CreatorRatingDistribution,
        crate::creators_v2::CreatorSeriesPopulationScope,
        crate::creators_v2::CreatorRatedPopulationScope,
        crate::creators_v2::CreatorSeriesGroup,
        crate::creators_v2::CreatorSeriesIssueListResponse,
        crate::creators_v2::CreatorIssueInsight,
        crate::creators_v2::CreatorSeriesInsight,
        crate::creators_v2::CreatorInsights,
        crate::creators_v2::CreatorDetailResponse,
        crate::creators_v2::CreatorComparisonRoleStat,
        crate::creators_v2::CreatorComparisonSeriesAggregate,
        crate::creators_v2::CreatorComparisonIssueRef,
        crate::creators_v2::CreatorComparisonItem,
        crate::creators_v2::CreatorComparisonCoverage,
        crate::creators_v2::CreatorComparisonResponse,
        crate::creators_v2::CreatorDiscoveryReason,
        crate::creators_v2::CreatorDiscoveryEntry,
        crate::creators_v2::CreatorDiscoveryView,
        crate::creators_v2::CreatorDiscoveryCoverage,
        crate::creators_v2::CreatorDiscoveryResponse,
        crate::creators_v2::CreatorTeamMember,
        crate::creators_v2::CreatorTeamIssueRef,
        crate::creators_v2::CreatorTeamSeriesRef,
        crate::creators_v2::CreatorTeamPair,
        crate::creators_v2::CreatorTeamCoverage,
        crate::creators_v2::CreatorTeamChemistryResponse,
        crate::creators_v2::CreatorMetricCalculation,
        crate::creators_v2::CreatorMetricIssue,
        crate::creators_v2::CreatorMetricPagination,
        crate::creators_v2::CreatorMetricDrilldown,
    ))
)]
struct CreatorsV2Doc;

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
    let mut doc = <CreatorsV2Doc as utoipa::OpenApi>::openapi();
    doc = doc.merge_from(<CreatorsV2ShowcaseDoc as utoipa::OpenApi>::openapi());
    doc
}
