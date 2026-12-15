//! Route registration for the `creators_v2` family.
//!
//! This file owns this family's entry in the single application route
//! registry (`mount`). The Vercel entry (`api/native_api.rs`) delegates
//! `/api/*` requests directly to the inner router built from `mount_all`
//! (#6754); there is no second ingress registry to keep in sync.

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

#[derive(utoipa::OpenApi)]
#[openapi(components(schemas(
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
)))]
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
    let mut doc = crate::creators_v2::contract_routes().into_openapi();
    doc = doc.merge_from(<CreatorsV2Doc as utoipa::OpenApi>::openapi());
    doc = doc.merge_from(<CreatorsV2ShowcaseDoc as utoipa::OpenApi>::openapi());
    doc
}
