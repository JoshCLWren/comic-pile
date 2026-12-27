use super::*;

// ---------------------------------------------------------------------------
// Wire schemas (field-for-field parity with app/schemas/cbl_source.py and
// app/schemas/cbl_comicvine_lookup.py)
// ---------------------------------------------------------------------------

/// Reader-safe summary of one active persisted CBL source list.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblSourceListDiscoveryItem {
    pub id: i32,
    pub name: String,
    /// Raw stored path: Python's discovery response deliberately returns the
    /// unprojected `source_path` (see `list_cbl_source_previews`).
    pub source_path: String,
    pub source_repository: String,
    pub declared_issue_count: Option<i32>,
    pub entry_count: Option<i32>,
    pub content_hash: String,
    pub revision_sha: String,
}

/// One ordered source occurrence inside a CBL list.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblSourceEntryDetail {
    pub position: i32,
    pub series_name: String,
    pub issue_number: String,
    pub volume_year: Option<i32>,
    pub publication_year: Option<i32>,
    pub comicvine_issue_id: Option<String>,
    pub comicvine_volume_id: Option<String>,
}

/// One active CBL source list with one bounded page of ordered occurrences.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblSourceListDetail {
    pub id: i32,
    pub name: String,
    pub source_path: String,
    pub source_repository: String,
    pub source_ref: String,
    pub declared_issue_count: Option<i32>,
    pub content_hash: String,
    pub revision_sha: String,
    pub entries_total: i32,
    // Keyset conversion is owned by #7605 (CBL sources paging).
    pub entries_offset: i32,
    pub entries_limit: i32,
    pub entries: Vec<CblSourceEntryDetail>,
}

/// One Comic Vine occurrence in the shared CBL catalog.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblComicvineOccurrence {
    pub list_id: i32,
    pub list_name: String,
    pub source_path: String,
    pub source_repository: String,
    pub source_ref: String,
    pub revision_sha: String,
    pub position: i32,
    pub series_name: String,
    pub issue_number: String,
    pub volume_year: Option<i32>,
    pub publication_year: Option<i32>,
    pub comicvine_issue_id: String,
    pub comicvine_volume_id: Option<String>,
}

/// A page of Comic Vine occurrences with shared-catalog totals.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CblComicvineOccurrencePage {
    pub comicvine_issue_id: String,
    pub occurrences_total: i32,
    pub lists_total: i32,
    // Keyset conversion is owned by #7605 (CBL occurrences paging).
    pub occurrences_offset: i32,
    pub occurrences_limit: i32,
    pub occurrences: Vec<CblComicvineOccurrence>,
}

// ---------------------------------------------------------------------------
// Query parameters. Parsed as raw strings so malformed or out-of-range values
// produce FastAPI-compatible 422 validation envelopes instead of axum's 400.
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct DiscoverCblSourcesParams {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GetCblSourceListParams {
    // Keyset conversion is owned by #7605 (CBL sources paging).
    #[serde(default)]
    pub offset: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CblOccurrenceParams {
    // Keyset conversion is owned by #7605 (CBL occurrences paging).
    #[serde(default)]
    pub offset: Option<String>,
    #[serde(default)]
    pub limit: Option<String>,
}
