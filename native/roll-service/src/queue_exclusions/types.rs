//! Request and response bodies of the queue-exclusion contract.

use serde::{Deserialize, Serialize};

/// Source container that produced a bulk queue exclusion.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct QueueExclusionSource {
    /// `reading_list`, `reading_plan`, or `crossover`.
    pub kind: String,
    pub id: i32,
    pub name: String,
}

/// Bulk exclusion request for a set of series (threads).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BulkQueueExclusionRequest {
    /// Owned thread IDs to remove from the active queue.
    pub thread_ids: Vec<i32>,
    /// Container the removal was initiated from.
    ///
    /// Omitted for a direct single-thread "Remove from Queue" action. The
    /// exclusion is still durable and reader-owned, but no container
    /// provenance group is invented for it (#5704).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<QueueExclusionSource>,
}

/// Persisted exclusion group returned after a bulk removal.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct QueueExclusionGroup {
    pub id: i32,
    pub source_kind: String,
    /// Reading list the removal came from, while that list still exists.
    pub source_id: Option<i32>,
    pub source_name: String,
    pub created_at: String,
}

/// Bulk exclusion response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BulkQueueExclusionResponse {
    /// Created provenance group when at least one thread was excluded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<QueueExclusionGroup>,
    pub excluded_thread_ids: Vec<i32>,
}

/// Bulk restore request for an explicit set of threads.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BulkQueueRestoreRequest {
    pub thread_ids: Vec<i32>,
}

/// Bulk restore response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BulkQueueRestoreResponse {
    pub restored_thread_ids: Vec<i32>,
}

/// Scoped excluded-status check for a set of threads.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ExcludedStatusCheckRequest {
    pub thread_ids: Vec<i32>,
}

/// Scoped excluded-status check response.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExcludedStatusCheckResponse {
    /// Requested thread IDs currently excluded for the reader.
    pub excluded_thread_ids: Vec<i32>,
    /// Requested thread IDs currently active in the queue for the reader.
    ///
    /// Used by container bulk actions to exclude completed/inactive series from
    /// removable selections without per-thread lookups.
    pub active_thread_ids: Vec<i32>,
}
