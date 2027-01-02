//! Exact-ID owner-scoped thread summary batch read (#6684).
//!
//! `POST /api/v2/threads:batchGet` resolves the Roll snooze shelf's browser
//! snooze IDs without scanning a full Queue page. One set-based statement
//! returns only the thread id, title and canonical representative cover URL
//! (the next-unread confirmed issue's cover, falling back to the first
//! confirmed issue with a cover — the same rule `threads_maintenance`
//! applies to Queue rows) for the requested owned threads. Unowned or
//! missing IDs are omitted, so another reader's data can never leak through
//! a guessed ID. The batch is bounded to the browser snooze cookie limit
//! (200 IDs, `MAX_ROLL_SNOOZES` on the client).

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{extract::State, Json};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use utoipa_axum::router::OpenApiRouter;

/// Maximum distinct thread IDs accepted in one batch summary request. Matches
/// the browser snooze cookie bound (`MAX_ROLL_SNOOZES` in
/// `frontend/src/services/api-roll.ts`).
pub(crate) const MAX_BATCH_SUMMARY_IDS: usize = 200;

/// Exact-ID summary request for `POST /api/v2/threads:batchGet`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ThreadSummaryBatchRequest {
    /// Owned thread IDs to summarize; de-duplicated server-side and capped
    /// at 200 distinct positive IDs.
    #[schema(min_length = 1, max_length = 200)]
    pub thread_ids: Vec<i32>,
}

/// One narrow thread summary: id, title and representative cover only.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ThreadSummary {
    pub id: i32,
    pub title: String,
    /// Canonical representative cover: the next-unread confirmed issue's
    /// provider CDN URL, else the first confirmed issue with a cover. Null
    /// when the series has no confirmed cover.
    #[schema(required)]
    pub series_cover_image_url: Option<String>,
}

/// Batch summary response. Threads appear in requested-ID order; unowned or
/// missing IDs are omitted.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ThreadSummaryBatchResponse {
    pub threads: Vec<ThreadSummary>,
}

fn bad_request(detail: String) -> ApiError {
    ApiError::BadRequest(detail)
}

/// Normalize a requested thread-ID set: drop non-positive ids, de-duplicate
/// preserving first-seen order, and enforce the snooze bound before any SQL.
/// The bound is enforced as each new distinct ID is seen — the 201st distinct
/// positive ID rejects immediately — so normalization storage and membership
/// work stay bounded by `MAX_BATCH_SUMMARY_IDS` however large the request is.
fn normalize_thread_ids(ids: Vec<i32>) -> Result<Vec<i32>, ApiError> {
    let mut normalized: Vec<i32> = Vec::new();
    let mut seen: HashSet<i32> = HashSet::new();
    for id in ids.into_iter().filter(|id| *id > 0) {
        if seen.contains(&id) {
            continue;
        }
        if normalized.len() >= MAX_BATCH_SUMMARY_IDS {
            return Err(bad_request(format!(
                "thread_ids must contain at most {MAX_BATCH_SUMMARY_IDS} ids"
            )));
        }
        seen.insert(id);
        normalized.push(id);
    }
    if normalized.is_empty() {
        return Err(bad_request(
            "thread_ids must contain at least one positive id".to_string(),
        ));
    }
    Ok(normalized)
}

/// Set-based summary statement. The cover selection mirrors
/// `threads_maintenance`: each issue first takes its confirmed ComicVine
/// mapping by [`crate::mapping_election`], then the thread takes the next
/// unread issue's cover, falling back to the first covered issue by
/// position. Owner scoping (`user_id = $1`) is part of the requested CTE,
/// so foreign IDs resolve to no row rather than another reader's summary.
fn thread_summaries_sql() -> String {
    r#"
WITH requested AS (
    SELECT t.id, t.title, t.next_unread_issue_id
    FROM threads t
    WHERE t.user_id = $1 AND t.id = ANY($2::int[])
),
issue_cover AS (
    SELECT DISTINCT ON (i.id)
           i.id AS issue_id, i.thread_id, i.position,
           {cover_url_expr} AS cover_url
    FROM requested p
    JOIN issues i ON i.thread_id = p.id AND i.merged_into_issue_id IS NULL
    JOIN issue_external_identity_mappings m
        ON m.issue_id = i.id AND m.status = 'confirmed'
    JOIN external_identities ei
        ON ei.id = m.external_identity_id
       AND ei.entity_type = 'issue'
       AND ei.provider = 'comicvine'
    {typed_cover_join}
    ORDER BY i.id, {election}
),
series_cover AS (
    SELECT DISTINCT ON (ic.thread_id) ic.thread_id, ic.cover_url
    FROM issue_cover ic
    JOIN requested p ON p.id = ic.thread_id
    WHERE ic.cover_url IS NOT NULL
    ORDER BY ic.thread_id,
             COALESCE(ic.issue_id = p.next_unread_issue_id, false) DESC,
             ic.position,
             ic.issue_id
)
SELECT p.id, p.title, cov.cover_url
FROM requested p
LEFT JOIN series_cover cov ON cov.thread_id = p.id
"#
    .replace(
        "{cover_url_expr}",
        &crate::threads_maintenance::cover_url_expression(),
    )
    .replace("{election}", &crate::mapping_election::order_by("m"))
    .replace(
        "{typed_cover_join}",
        crate::threads_maintenance::TYPED_COVER_JOIN,
    )
}

/// `POST /api/v2/threads:batchGet` — bounded exact-ID thread summaries.
///
/// Resolves the Roll snooze shelf's missing IDs in one owner-scoped,
/// set-based read instead of a 200-row Queue scan. Requested IDs are
/// de-duplicated and capped at the browser snooze bound (200); unowned or
/// missing IDs are omitted from the response.
#[utoipa::path(
    post,
    path = "/api/v2/threads:batchGet",
    tag = "threads",
    operation_id = "batch_get_thread_summaries",
    description = "Resolve owner-scoped thread summaries (id, title and representative cover) for an exact set of thread IDs in one bounded set-based read. IDs are de-duplicated and capped at 200; unowned or missing IDs are omitted. Used by the Roll snooze shelf instead of scanning a full Queue page (#6684).",
    request_body = ThreadSummaryBatchRequest,
    responses(
        (status = 200, description = "Owned thread summaries in requested-ID order", body = ThreadSummaryBatchResponse),
        (status = 400, description = "thread_ids is empty or exceeds the 200-ID bound", body = crate::ErrorBody<'static>),
        (status = 401, description = "Not authenticated", body = crate::ErrorBody<'static>)
    ),
    security(("HTTPBearer" = []))
)]
pub async fn batch_get_thread_summaries(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Json(request): Json<ThreadSummaryBatchRequest>,
) -> Result<Json<ThreadSummaryBatchResponse>, ApiError> {
    let thread_ids = normalize_thread_ids(request.thread_ids)?;
    let connection = db::checkout(&state).await?;
    let rows = connection
        .query(&thread_summaries_sql(), &[&user.id(), &thread_ids])
        .await
        .map_err(db::query_error)?;
    let mut by_id: HashMap<i32, ThreadSummary> = HashMap::with_capacity(rows.len());
    for row in &rows {
        let id: i32 = row.try_get(0).map_err(db::query_error)?;
        by_id.insert(
            id,
            ThreadSummary {
                id,
                title: row.try_get(1).map_err(db::query_error)?,
                series_cover_image_url: row.try_get(2).map_err(db::query_error)?,
            },
        );
    }
    let threads = thread_ids
        .into_iter()
        .filter_map(|id| by_id.remove(&id))
        .collect();
    Ok(Json(ThreadSummaryBatchResponse { threads }))
}

/// The runtime mount and canonical contract share one registration.
pub(crate) fn contract_routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new().routes(utoipa_axum::routes!(batch_get_thread_summaries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_deduplicates_preserving_order_and_drops_non_positive() {
        assert_eq!(
            normalize_thread_ids(vec![300, 1, 300, 0, -5, 42, 1]).expect("valid ids"),
            vec![300, 1, 42]
        );
    }

    #[test]
    fn normalize_rejects_empty_and_over_bound_batches() {
        assert!(normalize_thread_ids(vec![]).is_err());
        assert!(normalize_thread_ids(vec![0, -1]).is_err());
        let over_bound: Vec<i32> = (1..=201).collect();
        assert!(normalize_thread_ids(over_bound).is_err());
        let at_bound: Vec<i32> = (1..=200).collect();
        assert_eq!(
            normalize_thread_ids(at_bound.clone()).expect("at bound"),
            at_bound
        );
        // Duplicates collapse before the bound applies.
        let duplicated: Vec<i32> = std::iter::repeat_n(7, 250).collect();
        assert_eq!(
            normalize_thread_ids(duplicated).expect("one distinct id"),
            vec![7]
        );
    }

    #[test]
    fn normalize_rejects_oversized_input_at_the_first_excess_distinct_id() {
        // The 201st distinct positive ID appears early, followed by a long
        // tail: rejection must not depend on normalizing the whole request.
        let mut oversized: Vec<i32> = (1..=201).collect();
        oversized.extend(10_000..20_000);
        assert!(normalize_thread_ids(oversized).is_err());

        // A large input whose positive IDs collapse to exactly the bound by
        // duplication is still accepted, preserving duplicate normalization.
        let mut duplicated_at_bound: Vec<i32> = (1..=200).collect();
        duplicated_at_bound.extend(std::iter::repeat_n(1, 10_000));
        duplicated_at_bound.extend([0, -9]);
        let normalized =
            normalize_thread_ids(duplicated_at_bound).expect("duplicates collapse to bound");
        assert_eq!(normalized.len(), MAX_BATCH_SUMMARY_IDS);
        assert_eq!(normalized.first(), Some(&1));
        assert_eq!(normalized.last(), Some(&200));
    }

    #[test]
    fn summary_sql_is_owner_scoped_and_reuses_the_queue_cover_rule() {
        let sql = thread_summaries_sql();
        assert!(sql.contains("WHERE t.user_id = $1 AND t.id = ANY($2::int[])"));
        assert!(sql.contains("SELECT DISTINCT ON (i.id)"));
        assert!(sql.contains("ORDER BY i.id, m.confidence DESC NULLS LAST, m.external_identity_id"));
        assert!(sql.contains("COALESCE(ic.issue_id = p.next_unread_issue_id, false) DESC"));
        assert!(sql.contains("ic.position"));
        assert!(!sql.contains("{cover_url_expr}"));
    }

    #[test]
    fn batch_get_summaries_custom_method_is_in_domain_contract() {
        let document = serde_json::to_value(contract_routes().into_openapi())
            .expect("thread summaries OpenAPI");
        let operation = &document["paths"]["/api/v2/threads:batchGet"]["post"];
        assert_eq!(operation["operationId"], "batch_get_thread_summaries");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadSummaryBatchRequest"
        );
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadSummaryBatchResponse"
        );
        assert_eq!(
            operation["security"],
            serde_json::json!([{"HTTPBearer": []}])
        );
        for status in ["400", "401"] {
            assert_eq!(
                operation["responses"][status]["content"]["application/json"]["schema"]["$ref"],
                "#/components/schemas/ErrorBody"
            );
        }
        let summary = ThreadSummary {
            id: 4,
            title: "Example".into(),
            series_cover_image_url: None,
        };
        let serialized = serde_json::to_value(summary).expect("serialize summary");
        assert_eq!(
            serialized.get("series_cover_image_url"),
            Some(&serde_json::Value::Null)
        );
        assert!(
            document["components"]["schemas"]["ThreadSummary"]["required"]
                .as_array()
                .expect("required fields")
                .iter()
                .any(|key| key == "series_cover_image_url")
        );
        for schema in [
            "ErrorBody",
            "ThreadSummaryBatchRequest",
            "ThreadSummary",
            "ThreadSummaryBatchResponse",
        ] {
            assert!(
                document["components"]["schemas"][schema].is_object(),
                "missing {schema} in contract"
            );
        }
        let fields = document["components"]["schemas"]["ThreadSummary"]["properties"]
            .as_object()
            .expect("summary fields");
        assert_eq!(
            fields.len(),
            3,
            "summary must expose only id/title/cover: {fields:?}"
        );
    }
}
