//! Creator list, summary and detail wire types.

use super::*;

// ---------------------------------------------------------------------------
// Wire DTOs
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorSummaryCoverage {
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

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq)]
pub struct CreatorSummaryItem {
    pub canonical_creator_key: String,
    pub display_name: String,
    pub normalized_roles: Vec<String>,
    #[schema(required)]
    pub average_rating: Option<f64>,
    pub ratings_count: i64,
    pub read_unrated_count: i64,
    pub upcoming_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorSummariesResponse {
    pub summaries: BTreeMap<String, CreatorSummaryItem>,
    pub coverage: CreatorSummaryCoverage,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorListItem {
    pub canonical_creator_key: String,
    pub display_name: String,
    pub normalized_roles: Vec<String>,
    #[schema(required)]
    pub average_rating: Option<f64>,
    pub ratings_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorListResponse {
    pub items: Vec<CreatorListItem>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
    pub next_cursor: Option<String>,
    pub coverage: CreatorSummaryCoverage,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorRoleStat {
    pub role: String,
    pub issue_count: i64,
    pub rated_issue_count: i64,
    #[schema(required)]
    pub average_rating: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorIssueRow {
    pub issue_id: i64,
    pub issue_number: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub status: String,
    pub roles: Vec<String>,
    #[schema(required)]
    pub effective_rating: Option<f64>,
    #[schema(required)]
    pub rating_timestamp: Option<String>,
    pub sort_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorRatingBucket {
    pub rating: f64,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorRatingDistribution {
    pub buckets: Vec<CreatorRatingBucket>,
    pub sample_count: i64,
    pub mean_rating: f64,
    pub median_rating: f64,
    pub min_rating: f64,
    pub max_rating: f64,
}

/// Every verified credited role contributes to the series aggregate.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CreatorSeriesPopulationScope {
    AllVerifiedCredits,
}

/// Only headline roles contribute to the headline rated list.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CreatorRatedPopulationScope {
    HeadlineRolesOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorSeriesGroup {
    pub series_key: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub rated_issue_count: i64,
    #[schema(required)]
    pub average_rating: Option<f64>,
    #[schema(required)]
    pub lowest_rating: Option<f64>,
    #[schema(required)]
    pub highest_rating: Option<f64>,
    pub roles: Vec<String>,
    pub unread_issue_count: i64,
    pub read_unrated_issue_count: i64,
    pub metadata_complete: bool,
    pub sort_key: String,
    pub population_scope: CreatorSeriesPopulationScope,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorSeriesIssueListResponse {
    pub series_key: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub roles: Vec<String>,
    pub rated_issue_count: i64,
    #[schema(required)]
    pub average_rating: Option<f64>,
    #[schema(required)]
    pub lowest_rating: Option<f64>,
    #[schema(required)]
    pub highest_rating: Option<f64>,
    pub metadata_complete: bool,
    pub population_scope: CreatorSeriesPopulationScope,
    pub issues: Vec<CreatorIssueRow>,
    pub total: i64,
    pub limit: i64,
    pub offset: i64,
    #[schema(required)]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorIssueInsight {
    pub issue_id: i64,
    pub issue_number: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub effective_rating: f64,
    pub roles: Vec<String>,
    pub sort_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorSeriesInsight {
    pub series_key: String,
    pub thread_id: i64,
    pub thread_title: String,
    pub rated_issue_count: i64,
    pub average_rating: f64,
    pub lowest_rating: f64,
    pub highest_rating: f64,
    pub roles: Vec<String>,
    pub metadata_complete: bool,
    pub sort_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorInsights {
    pub min_series_sample: i64,
    pub series_sample_met: bool,
    #[schema(required)]
    pub series_message: Option<String>,
    pub excluded_incomplete_series_count: i64,
    pub individual_issue_limit: i64,
    pub individual_issues_combined: bool,
    #[schema(required)]
    pub strongest_series: Option<CreatorSeriesInsight>,
    #[schema(required)]
    pub weakest_series: Option<CreatorSeriesInsight>,
    #[schema(required)]
    pub most_rated_series: Option<CreatorSeriesInsight>,
    pub highest_rated_issues: Vec<CreatorIssueInsight>,
    pub lowest_rated_issues: Vec<CreatorIssueInsight>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreatorDetailResponse {
    pub summary: CreatorSummaryItem,
    pub coverage: CreatorSummaryCoverage,
    pub role_stats: Vec<CreatorRoleStat>,
    pub series_groups: Vec<CreatorSeriesGroup>,
    pub series_groups_total: i64,
    pub series_groups_complete: bool,
    pub rated_issues: Vec<CreatorIssueRow>,
    pub rated_population_scope: CreatorRatedPopulationScope,
    pub headline_roles: Vec<String>,
    pub read_unrated_issues: Vec<CreatorIssueRow>,
    pub upcoming_issues: Vec<CreatorIssueRow>,
    #[schema(required)]
    pub next_cursor: Option<String>,
    #[schema(required)]
    pub rating_distribution: Option<CreatorRatingDistribution>,
    #[schema(required)]
    pub insights: Option<CreatorInsights>,
}

/// Internal library structure for loading creator detail data.
/// This is a simplified version of CreatorLibrary that only contains
/// the data needed for a single creator's detail page.
pub(super) struct DetailCreatorLibrary {
    pub issues: Vec<OwnedIssue>,
    pub credits: HashMap<i64, Vec<CreatorCredit>>,
    pub ratings: HashMap<i64, f64>,
    pub rating_timestamps: HashMap<i64, DateTime<Utc>>,
    pub coverage: CreatorSummaryCoverage,
    pub missing_rating_causes: HashMap<i64, String>,
}
