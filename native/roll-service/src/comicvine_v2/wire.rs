//! Wire contract types and query strings for the v2 ComicVine routes. Split from `comicvine_v2.rs` (#7428).

use super::*;

// ---------------------------------------------------------------------------
// Wire contract (mirrors app/schemas/comicvine_resolution.py).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ComicVineSeriesResult {
    pub comicvine_volume_id: i32,
    pub name: String,
    pub publisher: Option<String>,
    pub start_year: Option<i32>,
    pub issue_count: Option<i32>,
    pub site_detail_url: Option<String>,
    pub image_url: Option<String>,
    /// Evidence-based rank and score when the request supplied `issue_id`
    /// (#6348). Plain searches omit all three fields, so the frozen wire
    /// contract for existing callers is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_score: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<usize>,
}

/// Reader-facing explanation of a ranked candidate list (#6348).
///
/// `reason` and `next_steps` are present only when the surface must not
/// treat the top candidate as safe: no candidate was found, or two candidates
/// are close enough that only an explicit reader choice can resolve them.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct DiscoveryExplanation {
    pub issue_id: i32,
    pub series_name: String,
    pub ranked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub next_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineSeriesSearchResponse {
    pub query: String,
    pub results: Vec<ComicVineSeriesResult>,
    pub total_available: Option<i64>,
    // not-pagination: ComicVine's own provider offset, echoed to the caller.
    pub offset: i32,
    pub limit: i32,
    pub has_more: bool,
    /// `offset + results` can exceed `i32` at the accepted offset bound, so
    /// paging arithmetic is widened (#4636390843).
    // not-pagination: provider-side offset arithmetic, not local list paging.
    pub next_offset: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovery: Option<DiscoveryExplanation>,
}

impl ComicVineSeriesSearchResponse {
    pub(super) fn empty(query: String, offset: i32, limit: i32) -> Self {
        Self {
            query,
            results: Vec::new(),
            total_available: Some(0),
            offset,
            limit,
            has_more: false,
            next_offset: None,
            discovery: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ComicVineResolvedIssue {
    pub comicvine_issue_id: i32,
    pub series_name: Option<String>,
    pub volume_id: Option<i32>,
    pub issue_number: Option<String>,
    pub name: Option<String>,
    pub cover_date: Option<String>,
    pub store_date: Option<String>,
    pub image_url: Option<String>,
    pub site_detail_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct ComicVineIssueCandidate {
    pub comicvine_issue_id: i32,
    pub issue_number: Option<String>,
    pub name: Option<String>,
    pub cover_date: Option<String>,
    pub store_date: Option<String>,
    pub image_url: Option<String>,
    pub site_detail_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineResolveResponse {
    pub input: String,
    /// `issue`, `volume` or `search`.
    pub kind: String,
    pub validation_error: Option<String>,
    pub issue: Option<ComicVineResolvedIssue>,
    pub volume: Option<ComicVineSeriesResult>,
    pub issues: Vec<ComicVineIssueCandidate>,
}

impl ComicVineResolveResponse {
    pub(super) fn bare(input: String, kind: &str, validation_error: Option<&str>) -> Self {
        Self {
            input,
            kind: kind.to_owned(),
            validation_error: validation_error.map(str::to_owned),
            issue: None,
            volume: None,
            issues: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineSeriesIssuesResponse {
    pub comicvine_volume_id: i32,
    pub series_name: String,
    pub issues: Vec<ComicVineIssueCandidate>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueIdentityMapping {
    pub external_identity_id: i32,
    pub provider: String,
    pub comicvine_id: String,
    pub status: String,
    pub confidence: Option<f64>,
    pub evidence_source: Option<String>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueIdentityResponse {
    pub issue_id: i32,
    pub thread_id: i32,
    pub thread_title: String,
    pub has_confirmed_identity: bool,
    pub comicvine_issue_id: Option<String>,
    pub confirmed_mappings: Vec<IssueIdentityMapping>,
    pub candidate_mappings: Vec<IssueIdentityMapping>,
    pub has_unresolved: bool,
    /// Truthful result of the synchronous metadata hydration that `identity:confirm`
    /// and `identity:replace` attempt after the mapping commits (#5840). Always
    /// omitted on reads and on operations that never hydrate, so the frozen
    /// read wire contract is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_hydration: Option<MetadataHydration>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CanonicalCorrection {
    pub id: i32,
    pub field_name: String,
    pub provider_value: Option<String>,
    pub canonical_value: String,
    pub provenance: String,
    pub created_by: i32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MetadataCorrectionsResponse {
    pub issue_id: i32,
    pub corrections: Vec<CanonicalCorrection>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MetadataRefreshResponse {
    pub issue_id: i32,
    /// `true` only when this attempt stored a truthful metadata state
    /// (`outcome` is `complete` or `no_credits`).
    pub refreshed: bool,
    pub comicvine_issue_id: Option<String>,
    pub outcome: MetadataHydrationOutcome,
    /// Provider-requested delay before another explicit Retry, when throttled.
    pub retry_after_seconds: Option<u32>,
    /// HTTP status ComicVine refused with (for example 420 or 429), when
    /// this attempt reached the provider and it answered with an error.
    pub provider_status: Option<u16>,
}

/// Python `ConfirmIdentityRequest` (lax `int`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ConfirmIdentityRequest {
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_issue_id: i32,
}

/// Python `ReplaceIdentityRequest` (`reason` `max_length=500`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReplaceIdentityRequest {
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_issue_id: i32,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Python `MetadataCorrectionRequest`: unconstrained `str` fields (empty is
/// accepted), `reason` `max_length=500`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct MetadataCorrectionRequest {
    pub field_name: String,
    pub canonical_value: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ImportSeriesRequest {
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_volume_id: i32,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub reading_order_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub anchor_before_thread_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub anchor_after_thread_id: Option<i32>,
    #[serde(default, deserialize_with = "de_lax_i32")]
    pub already_read_count: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ImportSeriesIssueResult {
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_issue_id: i32,
    pub issue_number: Option<String>,
    pub issue_id: Option<i32>,
    pub outcome: String,
    pub hydration: String,
    pub conflict_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ImportSeriesResponse {
    pub thread_id: i32,
    pub series_name: String,
    #[serde(deserialize_with = "de_lax_i32")]
    pub comicvine_volume_id: i32,
    pub total_issues_in_series: i32,
    pub issues_adopted: i32,
    pub issues_skipped: i32,
    pub issues_conflict: i32,
    pub issue_results: Vec<ImportSeriesIssueResult>,
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub reading_order_id: Option<i32>,
    pub position: Option<i32>,
    pub total_items: Option<i32>,
    pub thread_created: bool,
}

/// Python `MetadataCorrectionRevertRequest` (lax `int`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct MetadataCorrectionRevertRequest {
    #[serde(deserialize_with = "de_lax_i32")]
    pub correction_id: i32,
}

// ---------------------------------------------------------------------------
// Query strings (FastAPI `Query(...)` declarations in the Python router).
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    #[serde(default = "default_limit", deserialize_with = "de_lax_i32")]
    pub limit: i32,
    #[serde(default, deserialize_with = "de_lax_i32")]
    // not-pagination: passed through to ComicVine's own API paging.
    pub offset: i32,
    /// Optional local issue whose confirmed context ranks the provider rows
    /// (#6348). Without it the route stays a plain provider search.
    #[serde(default, deserialize_with = "de_lax_opt_i32")]
    pub issue_id: Option<i32>,
}

pub(super) fn default_limit() -> i32 {
    10
}

#[derive(Debug, Deserialize)]
pub struct ResolveQuery {
    pub input: String,
}

#[derive(Debug, Deserialize)]
pub struct SeriesIssuesQuery {
    #[serde(default)]
    pub series_name: String,
}

pub(super) const NOT_A_COMICVINE_URL: &str = "That doesn't look like a ComicVine issue or volume URL. \
     Paste a comicvine.gamespot.com link or search by title instead.";
pub(super) const PROVIDER_NOT_CONFIGURED: &str = "ComicVine is not configured on this server, so pasted \
     links cannot be resolved. Search by title instead.";
pub(super) const RESOLVE_FAILED: &str = "We couldn't resolve that ComicVine link right now. Check the \
     link or search by title instead.";
