//! Tag wire types: request/response DTOs and their documented enums.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Wire types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Tag {
    pub id: i32,
    pub name: String,
    pub normalized_name: String,
    #[schema(value_type = TagScope)]
    pub scope: String,
    #[schema(required)]
    pub owner_user_id: Option<i32>,
    pub color: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NearMatch {
    pub id: i32,
    pub name: String,
    pub color: String,
    pub normalized_name: String,
    #[schema(value_type = TagScope)]
    pub scope: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TagListResponse {
    pub tags: Vec<Tag>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateTagRequest {
    pub name: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default = "default_scope")]
    #[schema(value_type = TagScope)]
    pub scope: String,
    #[serde(default = "default_true")]
    pub include_near_matches: bool,
}

fn default_color() -> String {
    "red".to_string()
}
fn default_scope() -> String {
    "private".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CreateTagResponse {
    pub tag: Tag,
    pub redirected_to_global: bool,
    pub near_matches: Vec<NearMatch>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct UpdateTagRequest {
    pub name: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TagAssignmentResponse {
    pub id: i32,
    pub tag_id: i32,
    pub target_type: String,
    pub target_id: i32,
    pub created_at: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AssignTagRequest {
    #[schema(value_type = TagTargetType)]
    pub target_type: String,
    pub target_id: i32,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BulkAssignRequest {
    #[schema(value_type = TagTargetType)]
    pub target_type: String,
    pub target_ids: Vec<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BulkAssignResponse {
    pub tag_id: i32,
    pub target_type: String,
    pub requested_ids: Vec<i32>,
    pub affected_ids: Vec<i32>,
    pub already_ids: Vec<i32>,
    pub still_inherited_ids: Vec<i32>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TagUsageResponse {
    pub tag_id: i32,
    pub total_assignments: i64,
    pub assignments_by_target_type: BTreeMap<String, i64>,
    pub references_removed_by_consumers: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TagDeleteResponse {
    pub tag_id: i32,
    pub assignments_removed: i64,
    pub references_removed_by_consumers: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct InheritanceSource {
    pub target_type: String,
    pub target_id: i32,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EffectiveTag {
    pub tag: Tag,
    pub direct: bool,
    pub sources: Vec<InheritanceSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct EffectiveTagsResponse {
    pub target_type: String,
    pub target_id: i32,
    pub direct_tags: Vec<Tag>,
    pub effective_tags: Vec<EffectiveTag>,
}

#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ThreadIssuesEffectiveTagsResponse {
    pub thread_id: i32,
    pub issues: Vec<EffectiveTagsResponse>,
}

// ---------------------------------------------------------------------------
// Query types
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Case-insensitive tag-name filter; blank means every visible tag
    pub search: Option<String>,
}

/// Visibility of a tag: shared with every reader, or owned by one reader.
///
/// Documentation-only: the wire value stays the stored string, and the
/// handlers reject any other request value with 400.
#[allow(dead_code)]
#[derive(utoipa::ToSchema)]
#[schema(rename_all = "lowercase")]
pub enum TagScope {
    Global,
    Private,
}

/// Reject a target kind outside the documented `TagTargetType` set.
///
/// `ContinuityPlan` is a historical wire value only: assignments written
/// before the canonical Reading List migration stay readable and removable,
/// but new assignments cannot target a retired legacy Plan (#6509).
pub(crate) fn validate_supported_target_type(target_type: &str) -> Result<(), crate::ApiError> {
    match target_type {
        "Issue" | "Thread" | "ReadingList" | "ContinuityPlan" => Ok(()),
        other => Err(super::bad_request(&format!(
            "Unsupported target type '{other}'. Supported types: Issue, Thread, ReadingList, ContinuityPlan"
        ))),
    }
}

/// Kinds of record a tag can be assigned to.
///
/// Documentation-only: the handlers reject any other request value with 400.
/// `ReadingList` is the canonical target; `ContinuityPlan` is retained only
/// so pre-migration assignments remain visible and removable.
#[allow(dead_code)]
#[derive(utoipa::ToSchema)]
pub enum TagTargetType {
    Issue,
    Thread,
    ReadingList,
    ContinuityPlan,
}
