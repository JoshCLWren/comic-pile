use super::*;

// Adoption plan (read-only) - mirrors app/api/issue_identity.py
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CblAdoptionPlanRequest {
    #[serde(default)]
    pub series_decisions: std::collections::HashMap<String, bool>,
    #[serde(default)]
    pub entry_decisions: std::collections::HashMap<String, bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CblSourceFingerprintResponse {
    pub source_list_id: i32,
    pub source_repository: String,
    pub source_path: String,
    pub content_hash: String,
    pub revision_sha: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CblAdoptionEntryResponse {
    pub collection_excluded: bool,
    pub collection_exclusion_reason: Option<String>,
    pub collection_exclusion_ids: Vec<i32>,
    pub cbl_position: i32,
    pub cbl_entry_id: i32,
    pub series_name: String,
    pub issue_number: String,
    pub series_group_id: String,
    pub volume_year: Option<i32>,
    pub publication_year: Option<i32>,
    pub adoption_class: String,
    pub adoption_decision: String,
    pub adopted: bool,
    pub comicvine_issue_id: Option<String>,
    pub comicvine_series_id: Option<String>,
    pub series_provider: Option<String>,
    pub series_external_id: Option<String>,
    pub resolved_issue_id: Option<i32>,
    pub canonical_issue_id: Option<i32>,
    pub read_status: Option<String>,
    pub read_at: Option<String>,
    pub resolution_status: String,
    pub is_duplicate_identity: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CblAdoptionSummaryResponse {
    pub reused_existing_count: i32,
    pub missing_would_create_count: i32,
    pub excluded_count: i32,
    pub unresolved_count: i32,
    pub awaiting_opt_in_count: i32,
    pub final_adopted_count: i32,
    pub final_adopted_order: Vec<i32>,
    pub reused_existing_positions: Vec<i32>,
    pub missing_would_create_positions: Vec<i32>,
    pub excluded_positions: Vec<i32>,
    pub unresolved_positions: Vec<i32>,
    pub awaiting_opt_in_positions: Vec<i32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CblAdoptionPreviewResponse {
    pub source: CblSourceFingerprintResponse,
    pub total_positions: i32,
    pub entries: Vec<CblAdoptionEntryResponse>,
    pub summary: CblAdoptionSummaryResponse,
}

pub fn cbl_series_group_id(entry: &serde_json::Map<String, JsonValue>) -> String {
    let external_series_id = entry
        .get("series_external_id")
        .or(entry.get("comicvine_series_id"));
    if let Some(v) = external_series_id {
        if !v.is_null() {
            let provider = entry
                .get("series_provider")
                .and_then(|p| p.as_str())
                .unwrap_or("comicvine")
                .trim()
                .to_lowercase();
            let id_str = match v {
                JsonValue::String(s) => s.clone(),
                JsonValue::Number(n) => n.to_string(),
                _ => v.to_string(),
            };
            return format!("provider-series:{}:{}", provider, id_str);
        }
    }
    let raw_name = entry
        .get("series_name")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    // Extract trailing year from the raw name before normalization, so that
    // "Nova (2007)" and "Nova (2013)" produce distinct group IDs even when
    // volume_year/publication_year are not explicitly set.
    let (name_for_hash, extracted_year) = match strip_trailing_volume_year(raw_name) {
        Some(stripped) => (
            normalize_series_title_for_match(stripped),
            raw_name[stripped.len()..]
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .to_string(),
        ),
        None => (normalize_series_title_for_match(raw_name), String::new()),
    };
    let year = entry
        .get("volume_year")
        .and_then(|v| if v.is_null() { None } else { Some(v.clone()) })
        .or(entry.get("publication_year").and_then(|v| {
            if v.is_null() {
                None
            } else {
                Some(v.clone())
            }
        }));
    let year_str = match year {
        Some(JsonValue::Number(n)) => n.to_string(),
        Some(JsonValue::String(s)) => s,
        _ => {
            if !extracted_year.is_empty() && extracted_year.chars().all(|c| c.is_ascii_digit()) {
                extracted_year
            } else {
                "unknown".to_string()
            }
        }
    };
    use std::collections::hash_map::DefaultHasher;
    use std::hash::Hash;
    let mut hasher = DefaultHasher::new();
    format!("{}|{}", name_for_hash, year_str).hash(&mut hasher);
    // Python uses hashlib.sha256(...).hexdigest()[:16]; for wire compatibility of grouping keys we should match.
    // Compute sha256-like via a simple approach is hard without dep; but grouping key must match Python's cbl_series_group_id.
    // We'll compute using sha2 via ring? not available. Instead, implement with a minimal sha256.
    let digest = sha256_hex(format!("{}|{}", name_for_hash, year_str).as_bytes());
    format!("source-series:{}", &digest[..16])
}
