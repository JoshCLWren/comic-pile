//! Per-series maintenance row projection for the Queue collection (#6204).

use serde::{Deserialize, Serialize};

/// Bounded number of affected exact issues returned per series row.
pub const MAINTENANCE_ISSUE_LIMIT: i64 = 50;

/// One affected exact issue in a series maintenance summary.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadMaintenanceIssue {
    pub issue_id: i32,
    pub issue_number: String,
    pub status: String,
    pub has_confirmed_identity: bool,
    // Serialized as `null` when the issue has no cover; the Queue's
    // maintenance projection pins the key present (#6756).
    #[schema(required)]
    pub cover_image_url: Option<String>,
}

/// Per-series issue maintenance counts and bounded direct-access issue rows.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadMaintenanceSummary {
    pub unmapped_issue_count: i32,
    pub mapped_missing_cover_count: i32,
    pub missing_cover_issue_count: i32,
    pub affected_issue_count: i32,
    pub affected_issues: Vec<ThreadMaintenanceIssue>,
    pub affected_issue_limit_reached: bool,
}
