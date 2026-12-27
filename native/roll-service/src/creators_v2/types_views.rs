//! Comparison, discovery, team and metric wire types and query parameters.

use super::*;

// Comparison wire DTOs
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonRoleStat {
    pub role: String,
    pub issue_count: i64,
    pub rated_issue_count: i64,
    pub average_rating: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonSeriesAggregate {
    pub thread_id: i64,
    pub thread_title: String,
    pub issue_count: i64,
    pub rated_issue_count: i64,
    pub average_rating: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonIssueRef {
    pub issue_id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub issue_number: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonItem {
    pub canonical_creator_key: String,
    pub display_name: String,
    pub normalized_roles: Vec<String>,
    pub average_rating: Option<f64>,
    pub median_rating: Option<f64>,
    pub ratings_count: i64,
    pub rating_distribution: BTreeMap<String, i64>,
    pub top_rating_rate: Option<f64>,
    pub role_stats: Vec<CreatorComparisonRoleStat>,
    pub strongest_series: Vec<CreatorComparisonSeriesAggregate>,
    pub min_rated_issues_per_series: i64,
    pub unread_upcoming_count: i64,
    pub read_unrated_count: i64,
    pub unread_issue_refs: Vec<CreatorComparisonIssueRef>,
    pub read_unrated_issue_refs: Vec<CreatorComparisonIssueRef>,
    pub max_issue_refs_per_group: i64,
    pub insufficient_data: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonCoverage {
    pub rated_issues_total: i64,
    pub rated_issues_with_creator_metadata: i64,
    pub ratings_complete: bool,
    pub read_unrated_issues_total: i64,
    pub read_unrated_issues_with_creator_metadata: i64,
    pub read_unrated_complete: bool,
    pub unread_issues_total: i64,
    pub unread_issues_with_creator_metadata: i64,
    pub upcoming_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorComparisonResponse {
    pub comparisons: BTreeMap<String, CreatorComparisonItem>,
    pub coverage: CreatorComparisonCoverage,
    pub insufficient_data_keys: Vec<String>,
}

// Discovery wire DTOs
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDiscoveryReason {
    pub metric: String,
    pub label: String,
    pub value: f64,
    pub threshold: f64,
    pub comparison: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDiscoveryEntry {
    pub canonical_creator_key: String,
    pub display_name: String,
    pub normalized_roles: Vec<String>,
    pub rated_issue_count: i64,
    pub average_rating: Option<f64>,
    pub median_rating: Option<f64>,
    pub rating_stddev: Option<f64>,
    pub rating_spread: Option<f64>,
    pub min_rating: Option<f64>,
    pub max_rating: Option<f64>,
    pub top_rating_rate: Option<f64>,
    pub top_rating_count: i64,
    pub unread_issue_count: i64,
    pub read_unrated_issue_count: i64,
    pub trend_direction: Option<String>,
    pub earlier_average_rating: Option<f64>,
    pub recent_average_rating: Option<f64>,
    pub trend_delta: Option<f64>,
    pub trend_sample_count: i64,
    pub reasons: Vec<CreatorDiscoveryReason>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDiscoveryView {
    pub mode: String,
    pub title: String,
    pub description: String,
    pub min_sample: i64,
    pub total: i64,
    pub truncated: bool,
    pub max_entries: i64,
    pub entries: Vec<CreatorDiscoveryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDiscoveryCoverage {
    pub rated_issues_total: i64,
    pub rated_issues_with_creator_metadata: i64,
    pub ratings_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDiscoveryResponse {
    pub views: Vec<CreatorDiscoveryView>,
    pub coverage: CreatorDiscoveryCoverage,
    pub minimum_reliable_sample: i64,
    pub max_entries_per_view: i64,
}

// Team chemistry wire DTOs
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamMember {
    pub canonical_creator_key: String,
    pub display_name: String,
    pub roles: Vec<String>,
    pub baseline_rated_count: i64,
    pub baseline_average_rating: Option<f64>,
    pub difference_from_baseline: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamIssueRef {
    pub issue_id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub issue_number: String,
    pub effective_rating: Option<f64>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamSeriesRef {
    pub thread_id: i64,
    pub thread_title: String,
    pub shared_issue_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamPair {
    pub pair_key: String,
    pub creators: Vec<CreatorTeamMember>,
    pub shared_rated_issue_count: i64,
    pub shared_average_rating: Option<f64>,
    pub shared_median_rating: Option<f64>,
    pub shared_rating_distribution: BTreeMap<String, i64>,
    pub shared_series: Vec<CreatorTeamSeriesRef>,
    pub shared_issue_refs: Vec<CreatorTeamIssueRef>,
    pub max_shared_issue_refs: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamCoverage {
    pub rated_issues_total: i64,
    pub rated_issues_with_creator_metadata: i64,
    pub ratings_complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorTeamChemistryResponse {
    pub pairs: Vec<CreatorTeamPair>,
    pub pairs_total: i64,
    pub min_shared_team_sample: i64,
    pub max_ranked_pairs: i64,
    pub coverage: CreatorTeamCoverage,
}

// Metric drilldown wire DTOs
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorMetricCalculation {
    pub formula: String,
    pub numerator: String,
    pub denominator: Option<String>,
    pub percentage: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorMetricIssue {
    pub issue_id: i64,
    pub thread_id: i64,
    pub thread_title: String,
    pub issue_number: String,
    pub status: String,
    pub effective_rating: Option<f64>,
    pub effective_rating_source: Option<String>,
    pub effective_rating_timestamp: Option<String>,
    pub creator_roles: Vec<String>,
    pub exclusion_reason: Option<String>,
    pub missing_rating_cause: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorMetricPagination {
    pub page: i64,
    pub page_size: i64,
    pub next_page_token: Option<i64>,
    pub total_pages: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorMetricDrilldown {
    pub metric_type: String,
    pub creator_key: String,
    pub calculation: CreatorMetricCalculation,
    pub total_count: i64,
    pub included_issues: Vec<CreatorMetricIssue>,
    pub excluded_issues: Vec<CreatorMetricIssue>,
    pub pagination: CreatorMetricPagination,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating_value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bucket_percentage: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_issue_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_rated_issue_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_average_rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_issue_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_rated_issue_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_average_rating: Option<f64>,
}

// ---------------------------------------------------------------------------
// Query param types
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorListQuery {
    pub search: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<String>,
    pub min_ratings: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorKeysQuery {
    pub keys: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorPageQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorSeriesIssuesQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorMetricQuery {
    pub role: Option<String>,
    pub rating_value: Option<String>,
    pub series_key: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CreatorMetricPageQuery {
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}
