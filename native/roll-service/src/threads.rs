//! Owner-scoped v2 reader threads collection.
//!
//! `GET /api/v2/threads` replaces the v1 `/api/v1/threads/` collection read
//! with a bounded, resource-oriented projection of the reader's active queue.
//! It preserves the real consumer contract: deterministic cursor pagination for
//! `position`, `title` and `created`, the authoritative whole-queue
//! `active_count`, case-insensitive title search, next-unread issue identity,
//! unread counts, tags, confirmed ComicVine mapping health and the confirmed
//! provider series metadata that distinguishes same-titled runs.
//!
//! Grouping, availability, frontier and blocking reasons come from the
//! canonical Reading List evaluator, which is the only execution authority. The
//! handler loads the bounded reading-order input snapshot, evaluates it in Rust,
//! and orders and slices the page with that result. The stored
//! `threads.is_blocked` column is not consulted for the active Queue.
//!
//! `POST /api/v2/threads` is the paired AIP-133 standard Create (#5702); its
//! handler lives in `thread_lifecycle` and shares the write path.

use axum::http::StatusCode;

use crate::{
    auth::VerifiedAccessClaims,
    db, option_inputs, reading_eligibility,
    threads_maintenance::{build_threads_sql, QueueBrowseFilter, ThreadMaintenanceSummary},
    ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use unicode_casefold::UnicodeCaseFold;

/// Page-statement count for this module, so the focused parity test can prove
/// the default collection read is one issued statement including authentication.
pub static PAGE_STATEMENTS_ISSUED: AtomicU64 = AtomicU64::new(0);

const DEFAULT_PAGE_SIZE: i64 = 50;
const MAX_PAGE_SIZE: i64 = 200;

/// One tag visible to the reader.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadTag {
    pub id: i32,
    pub name: String,
    pub normalized_name: String,
    pub scope: String,
    pub owner_user_id: Option<i32>,
    pub color: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Compact confirmed ComicVine mapping health for one queue row.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineMappingHealth {
    pub status: String,
    pub tracked_issue_count: i32,
    pub confirmed_issue_count: i32,
    pub needs_mapping_count: i32,
    pub needs_review_count: i32,
    pub metadata_missing_count: i32,
}

/// Confirmed provider series metadata for one queue row.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueSeriesMetadata {
    pub year: Option<i32>,
    pub volume: Option<String>,
    pub publisher: Option<String>,
}

/// Bulk exclusion provenance attached to an excluded queue thread (#5435).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueExclusionGroupRef {
    pub id: i32,
    pub source_kind: String,
    pub source_id: i32,
    pub source_name: String,
}

/// One reader threads collection item.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ThreadListItem {
    pub id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub status: String,
    pub last_activity_at: Option<String>,
    pub is_blocked: bool,
    pub blocking_reasons: Vec<String>,
    pub total_issues: Option<i32>,
    pub next_unread_issue_number: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub comicvine_mapping: Option<ComicVineMappingHealth>,
    pub manual_creator_credits: Value,
    pub tags: Vec<ThreadTag>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_metadata: Option<QueueSeriesMetadata>,
    /// Present when this excluded thread was removed as part of a bulk action.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queue_exclusion_group: Option<QueueExclusionGroupRef>,
    /// Derived series cover: the exact provider CDN URL of the thread's next
    /// unread confirmed issue, falling back to the first confirmed issue with a
    /// cover. Null when the series has no confirmed issue cover.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_cover_image_url: Option<String>,
    /// Issue-level unmapped/missing-cover counts and bounded direct-access
    /// rows for the maintenance browse filters (#6204).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maintenance: Option<ThreadMaintenanceSummary>,
}

/// Paginated reader threads collection.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ThreadListResponse {
    pub threads: Vec<ThreadListItem>,
    pub next_page_token: Option<String>,
    pub active_count: i32,
    /// Total active Queue rows matching the applied search, independent of the bounded page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filtered_count: Option<i32>,
}

/// The legacy single-thread response retained for the v1 and bare aliases.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ThreadDetailResponse {
    pub id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub status: String,
    pub last_rating: Option<f64>,
    pub last_activity_at: Option<String>,
    pub notes: Option<String>,
    pub is_test: bool,
    pub is_blocked: bool,
    pub blocking_reasons: Vec<String>,
    pub created_at: String,
    pub total_issues: Option<i32>,
    pub reading_progress: Option<String>,
    pub next_unread_issue_id: Option<i32>,
    pub next_unread_issue_number: Option<String>,
    pub manual_creator_credits: Value,
}

/// Query parameters for `GET /api/v2/threads`.
#[derive(Debug, Default, Deserialize)]
pub struct ThreadListQuery {
    pub search: Option<String>,
    pub sort: Option<String>,
    /// Alias for `sort` (legacy parameter name).
    pub order_by: Option<String>,
    pub page_size: Option<i64>,
    pub page_token: Option<String>,
    /// Issue-level maintenance filter: `all`, `unmapped`, or `missing_cover`.
    pub browse: Option<String>,
    /// Collection selector: `active` (default), `completed`, `excluded`, or `stale`.
    pub collection: Option<String>,
    /// Stale horizon in days (stale collection only; default 30).
    pub days: Option<i64>,
    /// Retired v1 filter: reject it instead of silently changing its meaning.
    pub collection_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct QueueCursor {
    sort: String,
    search: String,
    browse: QueueBrowseFilter,
    values: Vec<String>,
}

fn bad_request(detail: &str) -> ApiError {
    ApiError::BadRequest(detail.to_string())
}

fn unprocessable(detail: &str) -> ApiError {
    ApiError::Unprocessable(detail.to_string())
}

fn normalize_search(search: Option<&str>) -> String {
    search
        .map(|value| value.trim().case_fold().collect::<String>())
        .unwrap_or_default()
}

/// Canonical SQL expression that groups blocked rows last in display order.
///
/// The Queue list, the single-thread detail and the pending Roll offer all use
/// this expression, so evaluated reading eligibility is the single grouping
/// authority. `ids_param` is the calling statement's bind placeholder for the
/// sorted eligible-thread id array.
pub(crate) fn blocked_order_expr(ids_param: &str) -> String {
    format!("(NOT (t.id = ANY({ids_param}::int[])))")
}

/// Total display order for one threads collection sort.
///
/// Every branch ends in the unique `threads.id` primary key so a cursor page
/// can never split ties: equal queue positions, titles or timestamps still
/// resolve to one stable sequence across repeated read-only fetches (#3604).
fn order_expression(sort: &str, blocked: &str) -> String {
    match sort {
        "title" => "t.title, t.id".to_string(),
        "created" => "t.created_at DESC, t.id DESC".to_string(),
        _ => format!("({blocked}), t.queue_position, t.id"),
    }
}

/// Canonical 1-based display position for one thread as an SQL scalar expression.
///
/// This is the same dense `row_number()` ranking the Queue list uses over the
/// caller's active queue. It yields SQL NULL when `thread_expr` is not in that
/// queue (for example a completed thread), so callers must fall back to the
/// stored `queue_position` instead of reading NULL into an integer.
pub(crate) fn display_position_expr(user_expr: &str, thread_expr: &str, ids_param: &str) -> String {
    let blocked = blocked_order_expr(ids_param);
    format!(
        "(SELECT ranked.display_position FROM (
             SELECT t.id,
                    row_number() OVER (ORDER BY {blocked}, t.queue_position, t.id)::int AS display_position
             FROM threads t
             WHERE t.user_id = {user_expr} AND t.status = 'active'
               AND t.queue_position >= 1
         ) ranked WHERE ranked.id = {thread_expr})"
    )
}

/// Sorted eligible thread ids for the canonical block-grouping
/// expression, built from the same projection the Queue list uses.
pub(crate) fn eligible_candidate_ids(
    validated: &crate::reading_constraints::ValidatedReadingInputs,
) -> Result<Vec<i32>, ApiError> {
    let projection = ReadingProjection::build(validated)?;
    let mut ids: Vec<i32> = projection.candidates.into_iter().collect();
    ids.sort_unstable();
    Ok(ids)
}

fn encode_cursor(cursor: &QueueCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("browse", Value::String(cursor.browse.as_str().to_string()));
    payload.insert(
        "values",
        Value::Array(
            cursor
                .values
                .iter()
                .map(|value| Value::String(value.clone()))
                .collect(),
        ),
    );
    #[allow(clippy::expect_used)]
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).expect("serializable cursor"))
}

fn decode_cursor(
    token: &str,
    sort: &str,
    search: &str,
    browse: QueueBrowseFilter,
) -> Result<QueueCursor, ApiError> {
    let invalid = || bad_request("Invalid Queue page token");
    let padded = token.trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD.decode(padded).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid()
    })?;
    let payload: Value = serde_json::from_slice(&raw).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        invalid()
    })?;
    let Some(object) = payload.as_object() else {
        return Err(invalid());
    };
    let cursor_sort = object
        .get("sort")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let cursor_search = object
        .get("search")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let cursor_browse = QueueBrowseFilter::parse(object.get("browse").and_then(Value::as_str))
        .map_err(|_| invalid())?;
    let raw_values = object
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if !matches!(cursor_sort, "position" | "title" | "created") {
        return Err(bad_request("Invalid Queue page token sort"));
    }
    let values: Option<Vec<String>> = raw_values
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect();
    let values = values.ok_or_else(|| bad_request("Invalid Queue page token values"))?;
    let expected = match cursor_sort {
        "position" => 3,
        _ => 2,
    };
    if values.len() != expected
        || (cursor_sort == "position" && !matches!(values[0].as_str(), "0" | "1"))
    {
        return Err(bad_request("Invalid Queue page token values"));
    }
    if cursor_sort != sort || cursor_search != search || cursor_browse != browse {
        return Err(bad_request(
            "Queue page token does not match current search, sort or browse filter",
        ));
    }
    Ok(QueueCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        browse: cursor_browse,
        values,
    })
}

/// Read one page of the authenticated reader's threads.
///
/// The default collection is the active queue. `collection=completed|excluded|stale`
/// selects the documented filtered reads. `order_by` is an alias for `sort`.
pub async fn list_threads(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Query(query): Query<ThreadListQuery>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    if query.collection_id.is_some() {
        return Err(unprocessable("collection_id is retired"));
    }
    let collection = query.collection.as_deref().unwrap_or("active");
    if !matches!(collection, "active" | "completed" | "excluded" | "stale") {
        return Err(bad_request(
            "collection must be one of: active, completed, excluded, stale",
        ));
    }

    let sort_raw = query
        .sort
        .as_deref()
        .or(query.order_by.as_deref())
        .unwrap_or(if collection == "active" { "position" } else { "created" });
    if !matches!(sort_raw, "position" | "title" | "created") {
        return Err(bad_request("sort must be one of: position, title, created"));
    }
    // Position has no meaning off the active queue; read it as created.
    let sort = if collection != "active" && sort_raw == "position" {
        "created"
    } else {
        sort_raw
    };

    let page_size = query.page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(unprocessable("page_size must be between 1 and 200"));
    }
    let raw_search = query.search.as_deref();
    if raw_search.is_some_and(str::is_empty) {
        return Err(unprocessable("search must be at least 1 character"));
    }
    let search = normalize_search(raw_search);

    match collection {
        "completed" => {
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_cursor(token, sort, &search, QueueBrowseFilter::All))
                .transpose()?;
            list_completed_page(&state, &claims, &search, sort, page_size, cursor.as_ref()).await
        }
        "excluded" => {
            list_excluded_page(
                &state,
                &claims,
                raw_search,
                sort,
                page_size,
                query.page_token.as_deref(),
            )
            .await
        }
        "stale" => {
            let days = query.days.unwrap_or(30);
            if days < 1 {
                return Err(unprocessable("days must be at least 1"));
            }
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_stale_cursor(token, sort, &search, days))
                .transpose()?;
            list_stale_page(&state, &claims, &search, sort, page_size, days, cursor.as_ref()).await
        }
        _ => {
            let browse = QueueBrowseFilter::parse(query.browse.as_deref())?;
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_cursor(token, sort, &search, browse))
                .transpose()?;

            // Grouping, availability and frontier require the evaluated graph before
            // the page can be ordered or sliced.
            let user = crate::auth::authenticate_claims(&state, &claims).await?;
            let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
            let projection = ReadingProjection::build(&validated)?;
            let preauthenticated = Some(user.id());

            let (_auth, active_count, filtered_count, list_names, rows) = query_page(
                &state,
                &claims,
                preauthenticated,
                Some(&projection),
                search.as_str(),
                sort,
                page_size,
                cursor.as_ref(),
                "active",
                browse,
            )
            .await?;
            let reasons = projection.reasons(&list_names);

            let mut rows = rows;
            let next_page_token = if rows.len() > page_size as usize {
                rows.truncate(page_size as usize);
                #[allow(clippy::expect_used)]
                let last = rows.last().expect("non-empty page");
                Some(encode_cursor(&QueueCursor {
                    sort: sort.to_string(),
                    search,
                    browse,
                    values: match sort {
                        "position" => vec![
                            if !projection.candidates.contains(&last.id) {
                                "1".into()
                            } else {
                                "0".into()
                            },
                            last.stored_position.to_string(),
                            last.id.to_string(),
                        ],
                        "title" => vec![last.title.clone(), last.id.to_string()],
                        // Python's cursor values use ``datetime.isoformat()`` while the
                        // response schema serializes ``Z``; keep the opaque token
                        // byte-compatible with the oracle that issued earlier cursors.
                        _ => vec![
                            last.created_at
                                .strip_suffix('Z')
                                .map(|value| format!("{value}+00:00"))
                                .unwrap_or_else(|| last.created_at.clone()),
                            last.id.to_string(),
                        ],
                    },
                }))
            } else {
                None
            };

            let threads: Vec<ThreadListItem> = rows
                .into_iter()
                .map(|row| row.into_item(Some(&projection), Some(&reasons)))
                .collect::<Result<Vec<_>, ApiError>>()?;

            Ok(Json(ThreadListResponse {
                threads,
                next_page_token,
                active_count,
                filtered_count: Some(filtered_count),
            }))
        }
    }
}

/// Read one owned thread using the exact ThreadDetail wire contract.
pub async fn get_thread_detail(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    axum::extract::Path(thread_id): axum::extract::Path<i32>,
) -> Result<Json<ThreadDetailResponse>, ApiError> {
    // The detail must rank by the same blocked expression as the Queue list so
    // the two views give the same position for the same thread.
    let user = crate::auth::authenticate_claims(&state, &claims).await?;
    let validated = option_inputs::load_option_inputs_contained(&state, user).await?;
    let candidates = eligible_candidate_ids(&validated)?;
    let position = display_position_expr("(SELECT user_id FROM auth)", "$4", "$5");
    let sql = format!(
        "WITH auth AS (
                 SELECT u.id AS user_id
                 FROM users u
                 WHERE u.username = $1
                   AND COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) <= $3
                   AND NOT EXISTS (SELECT 1 FROM revoked_tokens r WHERE r.jti = $2)
         )
         SELECT t.id, t.title, t.issues_remaining, t.queue_position,
                t.status, t.last_rating,
                to_char(t.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                t.notes, t.is_test, t.is_blocked,
                to_char(t.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                t.total_issues, t.reading_progress,
                t.next_unread_issue_id, t.manual_creator_credits::text,
                (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id),
                {position} AS computed_position
         FROM threads t
         JOIN auth ON auth.user_id = t.user_id
         WHERE t.id = $4",
    );
    let connection = db::checkout(&state).await?;
    let row = connection
        .query_opt(
            &sql,
            &[
                &claims.username(),
                &claims.jti(),
                &claims.expected_epoch()?,
                &thread_id,
                &candidates,
            ],
        )
        .await
        .map_err(db::query_error)?;
    let row = row.ok_or(ApiError::with_status(
        StatusCode::NOT_FOUND,
        "Thread not found".to_string(),
    ))?;

    // The canonical ranking is NULL for completed / non-queued threads, which
    // are reached through the owning read but are not in the active queue.
    // Keep their stored position rather than panicking on a NULL -> i32 read.
    let computed_position: Option<i32> = row.get(16);
    let stored_position: i32 = row.get(3);
    let queue_position = computed_position.unwrap_or(stored_position);
    // Position and visibility must use the same evaluated answer as Queue. A
    // stale stored flag must not make a strictly blocked frontier look readable
    // when the reader opens its Thread Detail.
    let is_blocked = !candidates.contains(&thread_id);

    Ok(Json(ThreadDetailResponse {
        id: row.get(0),
        title: row.get(1),
        issues_remaining: row.get(2),
        queue_position,
        status: row.get(4),
        last_rating: row.get(5),
        last_activity_at: row.get(6),
        notes: row.get(7),
        is_test: row.get(8),
        is_blocked,
        blocking_reasons: Vec::new(),
        created_at: row.get(10),
        total_issues: row.get(11),
        reading_progress: row.get(12),
        next_unread_issue_id: row.get(13),
        next_unread_issue_number: row.get::<_, Option<String>>(15),
        manual_creator_credits: row
            .get::<_, Option<String>>(14)
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_else(|| Value::Array(Vec::new())),
    }))
}

/// Read one page of the authenticated reader's completed threads.
pub async fn list_completed_threads(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Query(query): Query<ThreadListQuery>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let requested_sort = query.sort.as_deref().unwrap_or("created");
    if !matches!(requested_sort, "position" | "title" | "created") {
        return Err(bad_request("sort must be one of: position, title, created"));
    }
    let sort = if requested_sort == "position" {
        "created"
    } else {
        requested_sort
    };
    let page_size = query.page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(unprocessable("page_size must be between 1 and 200"));
    }
    let raw_search = query.search.as_deref();
    if raw_search.is_some_and(str::is_empty) {
        return Err(unprocessable("search must be at least 1 character"));
    }
    let search = normalize_search(raw_search);
    let cursor = query
        .page_token
        .as_deref()
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, &search, QueueBrowseFilter::All))
        .transpose()?;
    let (auth, _active_count, _filtered_count, _list_names, rows) = query_page(
        &state,
        &claims,
        None,
        None,
        &search,
        sort,
        page_size,
        cursor.as_ref(),
        "completed",
        QueueBrowseFilter::All,
    )
    .await?;
    validate_auth(&claims, &auth)?;
    let mut rows = rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: sort.to_string(),
                search,
                browse: QueueBrowseFilter::All,
                values: vec![
                    last.created_at
                        .strip_suffix('Z')
                        .map(|value| format!("{value}+00:00"))
                        .unwrap_or_else(|| last.created_at.clone()),
                    last.id.to_string(),
                ],
            })
        })
    } else {
        None
    };
    let threads = rows
        .into_iter()
        .map(|row| row.into_item(None, None))
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
    }))
}

async fn list_completed_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let (auth, _active_count, _filtered_count, _list_names, rows) = query_page(
        state,
        claims,
        None,
        None,
        search,
        sort,
        page_size,
        cursor,
        "completed",
        QueueBrowseFilter::All,
    )
    .await?;
    validate_auth(claims, &auth)?;
    let mut rows = rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: sort.to_string(),
                search: search.to_string(),
                browse: QueueBrowseFilter::All,
                values: match sort {
                    "title" => vec![last.title.clone(), last.id.to_string()],
                    _ => vec![
                        last.created_at
                            .strip_suffix('Z')
                            .map(|value| format!("{value}+00:00"))
                            .unwrap_or_else(|| last.created_at.clone()),
                        last.id.to_string(),
                    ],
                },
            })
        })
    } else {
        None
    };
    let threads = rows
        .into_iter()
        .map(|row| row.into_item(None, None))
        .collect::<Result<Vec<_>, ApiError>>()?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StaleCursor {
    sort: String,
    search: String,
    days: i64,
    values: Vec<String>,
}

fn encode_stale_cursor(cursor: &StaleCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("collection", Value::String("stale".to_string()));
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("days", Value::from(cursor.days));
    payload.insert(
        "values",
        Value::Array(
            cursor
                .values
                .iter()
                .map(|value| Value::String(value.clone()))
                .collect(),
        ),
    );
    #[allow(clippy::expect_used)]
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&payload).expect("serializable cursor"))
}

fn decode_stale_cursor(
    token: &str,
    sort: &str,
    search: &str,
    days: i64,
) -> Result<StaleCursor, ApiError> {
    let invalid = || bad_request("Invalid Queue page token");
    let padded = token.trim_end_matches('=');
    let raw = URL_SAFE_NO_PAD.decode(padded).map_err(|_| invalid())?;
    let payload: Value = serde_json::from_slice(&raw).map_err(|_| invalid())?;
    let object = payload.as_object().ok_or_else(invalid)?;
    if object.get("collection").and_then(Value::as_str) != Some("stale") {
        return Err(invalid());
    }
    let cursor_sort = object.get("sort").and_then(Value::as_str).ok_or_else(invalid)?;
    let cursor_search = object.get("search").and_then(Value::as_str).ok_or_else(invalid)?;
    let cursor_days = object.get("days").and_then(Value::as_i64).ok_or_else(invalid)?;
    let raw_values = object.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
    if !matches!(cursor_sort, "position" | "title" | "created") {
        return Err(bad_request("Invalid Queue page token sort"));
    }
    let values: Option<Vec<String>> = raw_values
        .iter()
        .map(|value| value.as_str().map(str::to_owned))
        .collect();
    let values = values.ok_or_else(|| bad_request("Invalid Queue page token values"))?;
    // stale cursor: (null_marker, last_activity_at_or_empty, id) for created/position,
    // (title, id) for title
    let expected = match cursor_sort {
        "title" => 2,
        _ => 3,
    };
    if values.len() != expected {
        return Err(bad_request("Invalid Queue page token values"));
    }
    if cursor_sort != sort || cursor_search != search || cursor_days != days {
        return Err(bad_request(
            "Queue page token does not match current search, sort or browse filter",
        ));
    }
    Ok(StaleCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        days: cursor_days,
        values,
    })
}

async fn list_stale_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    days: i64,
    cursor: Option<&StaleCursor>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let user = crate::auth::authenticate_claims(state, claims).await?;
    let validated = option_inputs::load_option_inputs_contained(state, user).await?;
    let projection = ReadingProjection::build(&validated)?;
    let mut available_ids: Vec<i32> = projection.candidates.iter().copied().collect();
    available_ids.sort_unstable();

    let (cursor_sql, cursor_params): (String, Vec<Param>) = match cursor {
        None => (String::new(), Vec::new()),
        Some(cursor) => match sort {
            "title" => {
                let title = cursor.values[0].clone();
                let id: i32 = cursor.values[1].parse().unwrap_or(0);
                (
                    "AND (t.title, t.id) > ($7::text, $8::int)".to_string(),
                    vec![Param::Text(title), Param::Int(id)],
                )
            }
            _ => {
                // values: [null_marker("1" nulls-first bucket, "0" non-null), last_activity_at, id]
                let is_null_bucket = cursor.values[0] == "1";
                let last_activity = cursor.values[1].clone();
                let id: i32 = cursor.values[2].parse().unwrap_or(0);
                if is_null_bucket {
                    (
                        "AND ((t.last_activity_at IS NULL AND t.id > $7::int) OR t.last_activity_at IS NOT NULL)".to_string(),
                        vec![Param::Int(id)],
                    )
                } else {
                    (
                        "AND (t.last_activity_at IS NULL OR t.last_activity_at > ($7::text)::timestamptz OR (t.last_activity_at = ($7::text)::timestamptz AND t.id > $8::int))".to_string(),
                        vec![Param::Text(last_activity), Param::Int(id)],
                    )
                }
            }
        },
    };

    let order_sql = match sort {
        "title" => "t.title, t.id",
        _ => "t.last_activity_at ASC NULLS FIRST, t.id",
    };

    // Single statement: auth + filtered stale rows + count.
    let sql = format!(
        "WITH auth AS (
             SELECT u.id AS user_id
             FROM users u
             WHERE u.username = $1
               AND COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) <= $3
               AND NOT EXISTS (SELECT 1 FROM revoked_tokens r WHERE r.jti = $2)
         ),
         me AS (SELECT user_id FROM auth),
         eligible AS (
             SELECT t.id
             FROM threads t
             JOIN me ON t.user_id = me.user_id
             WHERE t.status = 'active'
               AND t.id = ANY($4::int[])
               AND (t.last_activity_at < NOW() - make_interval(days => $5::int)
                    OR t.last_activity_at IS NULL)
               AND ($6 = '' OR t.title ILIKE '%' || $6 || '%')
         ),
         page AS (
             SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
                    t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
                    t.manual_creator_credits,
                    row_number() OVER (ORDER BY {order_sql})::int AS page_ord,
                    CASE WHEN t.total_issues IS NOT NULL
                         THEN (SELECT count(*)::int FROM issues i
                               WHERE i.thread_id = t.id AND i.status = 'unread')
                         ELSE t.issues_remaining END AS issues_remaining,
                    (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
             FROM threads t
             JOIN eligible e ON e.id = t.id
             WHERE TRUE
               {cursor_sql}
             ORDER BY {order_sql}
             LIMIT $9
         )
         SELECT json_build_object(
             'auth_ok', EXISTS(SELECT 1 FROM auth),
             'filtered_count', (SELECT count(*)::int FROM eligible),
             'rows', COALESCE((
                 SELECT json_agg(json_build_object(
                     'id', p.id,
                     'title', p.title,
                     'issues_remaining', p.issues_remaining,
                     'queue_position', p.queue_position,
                     'stored_position', p.queue_position,
                     'status', p.status,
                     'last_activity_at', CASE WHEN p.last_activity_at IS NULL THEN NULL
                        WHEN date_trunc('second', p.last_activity_at) = p.last_activity_at
                        THEN to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'is_blocked', p.is_blocked,
                     'total_issues', p.total_issues,
                     'next_issue_number', p.next_issue_number,
                     'series_cover_image_url', NULL,
                     'notes', p.notes,
                     'created_at', CASE WHEN date_trunc('second', p.created_at) = p.created_at
                        THEN to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'manual_creator_credits', p.manual_creator_credits,
                     'tags', '[]'::json,
                     'series_documents', '[]'::json,
                     'health', NULL,
                     'maintenance', NULL
                 ) ORDER BY p.page_ord)
                 FROM page p
             ), '[]'::json)
         )::text"
    );

    let expected_epoch = claims.expected_epoch()?;
    let mut params: Vec<Param> = vec![
        Param::Text(claims.username().to_string()),
        Param::Text(claims.jti().to_string()),
        Param::BigInt(expected_epoch),
        Param::IntArray(available_ids),
        Param::Int(days as i32),
        Param::Text(search.to_string()),
        Param::Int(0), // placeholder for cursor param alignment (unused)
        Param::Int(0),
        Param::BigInt(page_size + 1),
    ];
    // replace cursor param positions: our SQL uses $7/$8 when cursor exists.
    // Simpler: rebuild with dynamic param indices.
    drop(params);
    // Rebuild with dynamic indices.
    let base_count = 6usize; // $1..$6 used
    let mut dyn_params: Vec<Param> = vec![
        Param::Text(claims.username().to_string()),
        Param::Text(claims.jti().to_string()),
        Param::BigInt(expected_epoch),
        Param::IntArray({
            let mut ids: Vec<i32> = projection.candidates.iter().copied().collect();
            ids.sort_unstable();
            ids
        }),
        Param::Int(days as i32),
        Param::Text(search.to_string()),
    ];
    let (cursor_sql_dyn, cursor_params_dyn) = match cursor {
        None => (String::new(), Vec::new()),
        Some(c) => match sort {
            "title" => {
                let title = c.values[0].clone();
                let id: i32 = c.values[1].parse().unwrap_or(0);
                let p1 = base_count + 1;
                let p2 = base_count + 2;
                (
                    format!("AND (t.title, t.id) > (${p1}::text, ${p2}::int)"),
                    vec![Param::Text(title), Param::Int(id)],
                )
            }
            _ => {
                let is_null_bucket = c.values[0] == "1";
                let last_activity = c.values[1].clone();
                let id: i32 = c.values[2].parse().unwrap_or(0);
                let p1 = base_count + 1;
                let p2 = base_count + 2;
                if is_null_bucket {
                    (
                        format!("AND ((t.last_activity_at IS NULL AND t.id > ${p1}::int) OR t.last_activity_at IS NOT NULL)"),
                        vec![Param::Int(id)],
                    )
                } else {
                    (
                        format!("AND (t.last_activity_at IS NULL OR t.last_activity_at > (${p1}::text)::timestamptz OR (t.last_activity_at = (${p1}::text)::timestamptz AND t.id > ${p2}::int))"),
                        vec![Param::Text(last_activity), Param::Int(id)],
                    )
                }
            }
        },
    };
    let limit_idx = base_count + cursor_params_dyn.len() + 1;
    let sql = format!(
        "WITH auth AS (
             SELECT u.id AS user_id
             FROM users u
             WHERE u.username = $1
               AND COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) <= $3
               AND NOT EXISTS (SELECT 1 FROM revoked_tokens r WHERE r.jti = $2)
         ),
         me AS (SELECT user_id FROM auth),
         eligible AS (
             SELECT t.id
             FROM threads t
             JOIN me ON t.user_id = me.user_id
             WHERE t.status = 'active'
               AND t.id = ANY($4::int[])
               AND (t.last_activity_at < NOW() - make_interval(days => $5::int)
                    OR t.last_activity_at IS NULL)
               AND ($6 = '' OR t.title ILIKE '%' || $6 || '%')
         ),
         page AS (
             SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
                    t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
                    t.manual_creator_credits,
                    row_number() OVER (ORDER BY {order_sql})::int AS page_ord,
                    CASE WHEN t.total_issues IS NOT NULL
                         THEN (SELECT count(*)::int FROM issues i
                               WHERE i.thread_id = t.id AND i.status = 'unread')
                         ELSE t.issues_remaining END AS issues_remaining,
                    (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
             FROM threads t
             JOIN eligible e ON e.id = t.id
             WHERE TRUE
               {cursor_sql_dyn}
             ORDER BY {order_sql}
             LIMIT ${limit_idx}
         )
         SELECT json_build_object(
             'auth_ok', EXISTS(SELECT 1 FROM auth),
             'filtered_count', (SELECT count(*)::int FROM eligible),
             'rows', COALESCE((
                 SELECT json_agg(json_build_object(
                     'id', p.id,
                     'title', p.title,
                     'issues_remaining', p.issues_remaining,
                     'queue_position', p.queue_position,
                     'stored_position', p.queue_position,
                     'status', p.status,
                     'last_activity_at', CASE WHEN p.last_activity_at IS NULL THEN NULL
                        WHEN date_trunc('second', p.last_activity_at) = p.last_activity_at
                        THEN to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'is_blocked', p.is_blocked,
                     'total_issues', p.total_issues,
                     'next_issue_number', p.next_issue_number,
                     'series_cover_image_url', NULL,
                     'notes', p.notes,
                     'created_at', CASE WHEN date_trunc('second', p.created_at) = p.created_at
                        THEN to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                        ELSE to_char(p.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END,
                     'manual_creator_credits', p.manual_creator_credits,
                     'tags', '[]'::json,
                     'series_documents', '[]'::json,
                     'health', NULL,
                     'maintenance', NULL
                 ) ORDER BY p.page_ord)
                 FROM page p
             ), '[]'::json)
         )::text"
    );
    dyn_params.extend(cursor_params_dyn);
    dyn_params.push(Param::BigInt(page_size + 1));

    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        dyn_params.iter().map(Param::as_sql).collect();
    let connection = db::checkout(state).await?;
    let row = connection
        .query_one(&sql, &bindings)
        .await
        .map_err(db::query_error)?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    #[derive(Deserialize)]
    struct StalePayload {
        auth_ok: bool,
        filtered_count: i32,
        rows: Vec<PageRow>,
    }
    let payload: StalePayload = serde_json::from_str(&payload).map_err(|_| {
        ApiError::Internal("Internal Server Error".to_string())
    })?;
    if !payload.auth_ok {
        return Err(ApiError::Unauthorized("User not found".to_string()));
    }

    let mut rows = payload.rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            let values = match sort {
                "title" => vec![last.title.clone(), last.id.to_string()],
                _ => vec![
                    if last.last_activity_at.is_none() { "1".into() } else { "0".into() },
                    last.last_activity_at
                        .clone()
                        .unwrap_or_default()
                        .strip_suffix('Z')
                        .map(|v| format!("{v}+00:00"))
                        .unwrap_or_default(),
                    last.id.to_string(),
                ],
            };
            encode_stale_cursor(&StaleCursor {
                sort: sort.to_string(),
                search: search.to_string(),
                days,
                values,
            })
        })
    } else {
        None
    };

    let threads = rows
        .into_iter()
        .map(|row| row.into_item(Some(&projection), Some(&projection.reasons(&[]))))
        .collect::<Result<Vec<_>, ApiError>>()?;

    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: Some(payload.filtered_count),
    }))
}

/// Read one validated page of the authenticated reader's excluded threads.
///
/// Mirrors `thread_service.list_excluded_threads`: `position` has no meaning
/// off the active queue and is read as `created`, excluded rows hold no live
/// Queue ordinal (their `queue_position` is zero), and `active_count` is the
/// schema default of zero. Parameter validation (`search`, `sort`, `page_size`)
/// is the caller's responsibility (`thread_lifecycle::list_excluded_threads`).
pub(crate) async fn list_excluded_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    raw_search: Option<&str>,
    requested_sort: &str,
    page_size: i64,
    page_token: Option<&str>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let sort = if requested_sort == "position" {
        "created"
    } else {
        requested_sort
    };
    let search = normalize_search(raw_search);
    let cursor = page_token
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, &search, QueueBrowseFilter::All))
        .transpose()?;
    let (auth, _active_count, _filtered_count, _list_names, rows) = query_page(
        state,
        claims,
        None,
        None,
        &search,
        sort,
        page_size,
        cursor.as_ref(),
        "excluded",
        QueueBrowseFilter::All,
    )
    .await?;
    validate_auth(claims, &auth)?;
    let mut rows = rows;
    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: sort.to_string(),
                search,
                browse: QueueBrowseFilter::All,
                values: match sort {
                    "title" => vec![last.title.clone(), last.id.to_string()],
                    _ => vec![
                        last.created_at
                            .strip_suffix('Z')
                            .map(|value| format!("{value}+00:00"))
                            .unwrap_or_else(|| last.created_at.clone()),
                        last.id.to_string(),
                    ],
                },
            })
        })
    } else {
        None
    };
    let mut threads = rows
        .into_iter()
        .map(|mut row| {
            row.queue_position = 0;
            row.into_item(None, None)
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    attach_queue_exclusion_groups(state, claims, &mut threads).await?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
    }))
}

/// Attach bulk exclusion provenance to excluded thread list items in one query.
async fn attach_queue_exclusion_groups(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    threads: &mut [ThreadListItem],
) -> Result<(), ApiError> {
    if threads.is_empty() {
        return Ok(());
    }
    let ids: Vec<i32> = threads.iter().map(|thread| thread.id).collect();
    let connection = db::checkout(state).await?;
    let user_id: i32 = connection
        .query_one(
            "SELECT id FROM users WHERE username = $1",
            &[&claims.username()],
        )
        .await
        .map_err(db::query_error)?
        .get(0);
    let rows = connection
        .query(
            "SELECT t.id, g.id, g.source_kind, g.source_id, g.source_name \
             FROM threads t \
             JOIN queue_exclusion_groups g ON g.id = t.queue_exclusion_group_id \
             WHERE t.user_id = $1 AND t.id = ANY($2::int[]) AND t.status = 'excluded'",
            &[&user_id, &ids],
        )
        .await
        .map_err(db::query_error)?;
    drop(connection);
    let mut groups = std::collections::HashMap::with_capacity(rows.len());
    for row in rows {
        groups.insert(
            row.get::<_, i32>(0),
            QueueExclusionGroupRef {
                id: row.get(1),
                source_kind: row.get(2),
                source_id: row.get(3),
                source_name: row.get(4),
            },
        );
    }
    for thread in threads {
        if let Some(group) = groups.remove(&thread.id) {
            thread.queue_exclusion_group = Some(group);
        }
    }
    Ok(())
}

fn validate_auth(claims: &VerifiedAccessClaims, auth: &Option<AuthRow>) -> Result<(), ApiError> {
    let auth = auth
        .as_ref()
        .ok_or_else(|| ApiError::Unauthorized("User not found".to_string()))?;
    if auth.revoked {
        return Err(ApiError::Unauthorized("Token has been revoked".to_string()));
    }
    if claims.expected_epoch()? < auth.password_epoch {
        return Err(ApiError::Unauthorized(
            "Password changed; please sign in again.".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct AuthRow {
    password_epoch: i64,
    revoked: bool,
}

#[derive(Debug, Deserialize)]
struct ListName {
    id: i32,
    name: String,
}

#[derive(Debug, Deserialize)]
struct MappingHealthRow {
    tracked_issue_count: i32,
    confirmed_issue_count: i32,
    needs_mapping_count: i32,
    needs_review_count: i32,
    metadata_missing_count: i32,
}

#[derive(Debug, Deserialize)]
struct PageRow {
    id: i32,
    title: String,
    issues_remaining: i32,
    queue_position: i32,
    stored_position: i32,
    status: String,
    last_activity_at: Option<String>,
    is_blocked: bool,
    total_issues: Option<i32>,
    next_issue_number: Option<String>,
    notes: Option<String>,
    created_at: String,
    manual_creator_credits: Value,
    tags: Vec<ThreadTag>,
    series_documents: Vec<Value>,
    health: Option<MappingHealthRow>,
    series_cover_image_url: Option<String>,
    maintenance: Option<ThreadMaintenanceSummary>,
}

impl PageRow {
    fn into_item(
        self,
        projection: Option<&ReadingProjection>,
        reasons: Option<&HashMap<i32, Vec<String>>>,
    ) -> Result<ThreadListItem, ApiError> {
        let mut is_blocked = self.is_blocked;
        let mut blocking_reasons = Vec::new();
        let mut issues_remaining = self.issues_remaining;
        let mut next_unread_issue_number = self.next_issue_number;
        if let Some(projection) = projection {
            is_blocked = !projection.candidates.contains(&self.id);
            blocking_reasons = reasons
                .and_then(|reasons| reasons.get(&self.id))
                .cloned()
                .unwrap_or_default();
            if is_blocked && blocking_reasons.is_empty() {
                blocking_reasons.push(
                    if projection
                        .frontiers
                        .get(&self.id)
                        .is_some_and(Option::is_some)
                    {
                        "Series is outside the active queue".to_string()
                    } else {
                        "No available unread issue".to_string()
                    },
                );
            }
            issues_remaining = projection.unread_counts.get(&self.id).copied().unwrap_or(0);
            next_unread_issue_number = projection
                .frontiers
                .get(&self.id)
                .copied()
                .flatten()
                .and_then(|issue_id| projection.issue_numbers.get(&issue_id).cloned());
        }
        Ok(ThreadListItem {
            id: self.id,
            title: self.title.clone(),
            issues_remaining,
            queue_position: self.queue_position,
            status: self.status,
            last_activity_at: self.last_activity_at,
            is_blocked,
            blocking_reasons,
            total_issues: self.total_issues,
            next_unread_issue_number,
            notes: self.notes,
            created_at: self.created_at.clone(),
            comicvine_mapping: self.health.as_ref().map(|health| ComicVineMappingHealth {
                status: mapping_status(health, self.total_issues).to_string(),
                tracked_issue_count: health.tracked_issue_count,
                confirmed_issue_count: health.confirmed_issue_count,
                needs_mapping_count: health.needs_mapping_count,
                needs_review_count: health.needs_review_count,
                metadata_missing_count: health.metadata_missing_count,
            }),
            manual_creator_credits: match self.manual_creator_credits {
                Value::Array(values) => Value::Array(values),
                _ => Value::Array(Vec::new()),
            },
            tags: self.tags,
            series_metadata: series_metadata(&self.series_documents, &self.title),
            queue_exclusion_group: None,
            series_cover_image_url: self.series_cover_image_url,
            maintenance: self.maintenance,
        })
    }
}

fn mapping_status(health: &MappingHealthRow, total_issues: Option<i32>) -> &'static str {
    if health.tracked_issue_count == 0 || total_issues.is_none() {
        "not_applicable"
    } else if health.needs_review_count > 0 {
        "needs_review"
    } else if health.confirmed_issue_count == health.tracked_issue_count
        && health.tracked_issue_count > 0
        && health.metadata_missing_count == 0
    {
        "fully_mapped"
    } else if health.confirmed_issue_count > 0 {
        "partial"
    } else {
        "unresolved"
    }
}

fn cleaned_text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?;
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!collapsed.is_empty()).then_some(collapsed)
}

fn publication_year(metadata: &serde_json::Map<String, Value>) -> Option<i32> {
    if let Some(value) = metadata.get("start_year") {
        let year = match value {
            Value::Number(number) => number.as_i64().and_then(|v| i32::try_from(v).ok()),
            Value::String(text)
                if text.trim().len() == 4 && text.trim().chars().all(|c| c.is_ascii_digit()) =>
            {
                text.trim().parse().ok()
            }
            _ => None,
        };
        if year.is_some_and(|year| (1000..=9999).contains(&year)) {
            return year;
        }
    }
    for field in ["cover_date", "store_date"] {
        let Some(text) = metadata.get(field).and_then(Value::as_str) else {
            continue;
        };
        if let Some(matched) = find_year(text) {
            return Some(matched);
        }
    }
    None
}

fn find_year(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 4 <= bytes.len() {
        if let Some(window) = text.get(index..index + 4) {
            if window.bytes().all(|byte| byte.is_ascii_digit()) {
                if let Ok(year) = window.parse::<i32>() {
                    if (1900..=2099).contains(&year) {
                        return Some(year);
                    }
                }
            }
        }
        index += 1;
    }
    None
}

/// Pick the volume label carried by confirmed series metadata.
///
/// A label that merely repeats the thread title used to be suppressed so the
/// Queue would not render "Superman · Superman". That suppression was
/// indistinguishable from *missing* metadata to the client: after an exact
/// issue unmap/remap the row showed "Volume unknown" even though the series
/// document still named the volume (#5487). Keep preferring a more specific
/// label when one exists, but fall back to the title-matching value rather
/// than reporting an unknown volume for confirmed metadata.
fn run_label(metadata: &serde_json::Map<String, Value>, title: &str) -> Option<String> {
    let normalized_title = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .case_fold()
        .collect::<String>();
    let mut candidates = Vec::new();
    if let Some(volume) = metadata.get("volume") {
        candidates.push(volume.get("name"));
    }
    candidates.push(metadata.get("volume_name"));
    candidates.push(metadata.get("name"));
    let mut title_match = None;
    for candidate in candidates.into_iter().flatten() {
        if let Some(label) = cleaned_text(Some(candidate)) {
            if label.case_fold().collect::<String>() != normalized_title {
                return Some(label);
            }
            if title_match.is_none() {
                title_match = Some(label);
            }
        }
    }
    title_match
}

fn publisher(metadata: &serde_json::Map<String, Value>) -> Option<String> {
    match metadata.get("publisher") {
        Some(Value::Object(value)) => cleaned_text(value.get("name")),
        value => cleaned_text(value),
    }
}

fn series_metadata(documents: &[Value], title: &str) -> Option<QueueSeriesMetadata> {
    let metadata = documents.first()?.as_object()?;
    Some(QueueSeriesMetadata {
        year: publication_year(metadata),
        volume: run_label(metadata, title),
        publisher: publisher(metadata),
    })
}

/// One described blocker gate, detached from the evaluated snapshot.
struct BlockerGate {
    kind: String,
    origin: String,
    list_id: Option<i32>,
    issue_ids: Vec<i32>,
}

/// Evaluated reading-order projection for the active queue rows.
struct ReadingProjection {
    candidates: HashSet<i32>,
    unread_counts: HashMap<i32, i32>,
    frontiers: HashMap<i32, Option<i32>>,
    issue_numbers: HashMap<i32, String>,
    issue_threads: HashMap<i32, i32>,
    thread_titles: HashMap<i32, String>,
    gates: HashMap<i32, Vec<BlockerGate>>,
}

impl ReadingProjection {
    fn build(
        validated: &crate::reading_constraints::ValidatedReadingInputs,
    ) -> Result<Self, ApiError> {
        let inputs = validated.inputs();
        let evaluated = reading_eligibility::evaluate(validated)?;
        let queued: HashSet<i32> = inputs
            .core
            .stored
            .iter()
            .filter(|row| row.queue_position > 0)
            .map(|row| row.thread_id)
            .collect();
        let candidates: HashSet<i32> = evaluated
            .iter()
            .filter(|(thread_id, state)| state.eligible && queued.contains(thread_id))
            .map(|(thread_id, _)| *thread_id)
            .collect();
        let mut unread_counts = HashMap::new();
        let mut issue_numbers = HashMap::new();
        let mut issue_threads = HashMap::new();
        let mut thread_titles = HashMap::new();
        for thread in &inputs.core.threads {
            thread_titles.insert(thread.id, thread.title.clone());
        }
        for issue in &inputs.core.issues {
            issue_numbers.insert(issue.id, issue.issue_number.clone());
            issue_threads.insert(issue.id, issue.thread_id);
            if issue.status != "read" && !inputs.excluded_issue_ids.contains(&issue.id) {
                *unread_counts.entry(issue.thread_id).or_insert(0) += 1;
            }
        }
        let mut frontiers = HashMap::new();
        let mut gates = HashMap::new();
        for (thread_id, state) in &evaluated {
            frontiers.insert(*thread_id, state.next_issue_id);
            gates.insert(
                *thread_id,
                crate::reading_blocker_projection::describe_blocker_gates(state.blockers.clone())
                    .into_iter()
                    .map(|gate| BlockerGate {
                        kind: gate.blocker.kind,
                        origin: gate.blocker.origin.unwrap_or_default(),
                        list_id: gate.blocker.list_id,
                        issue_ids: gate.described_issue_ids,
                    })
                    .collect(),
            );
        }
        Ok(Self {
            candidates,
            unread_counts,
            frontiers,
            issue_numbers,
            issue_threads,
            thread_titles,
            gates,
        })
    }

    fn reasons(&self, list_names: &[ListName]) -> HashMap<i32, Vec<String>> {
        let list_names: HashMap<i32, &str> = list_names
            .iter()
            .map(|list| (list.id, list.name.as_str()))
            .collect();
        let mut reasons = HashMap::new();
        for (thread_id, gates) in &self.gates {
            let mut thread_reasons = Vec::new();
            for gate in gates {
                if gate.kind == "reading_cycle" {
                    let names: Vec<String> = gate
                        .issue_ids
                        .iter()
                        .filter_map(|issue_id| {
                            Some(format!(
                                "{} #{}",
                                self.thread_titles.get(self.issue_threads.get(issue_id)?)?,
                                self.issue_numbers.get(issue_id)?
                            ))
                        })
                        .take(3)
                        .collect();
                    let detail = if names.is_empty() {
                        "Reading constraint cycle".to_string()
                    } else {
                        format!("Reading constraint cycle involving {}", names.join(", "))
                    };
                    thread_reasons.push(format!("{detail}. Open Reading Graph to repair."));
                    continue;
                }
                let origin = blocker_origin(gate, &list_names);
                for issue_id in &gate.issue_ids {
                    let label = match (
                        self.issue_threads.get(issue_id),
                        self.issue_numbers.get(issue_id),
                    ) {
                        (Some(thread_id), Some(number)) => format!(
                            "{} #{}",
                            self.thread_titles
                                .get(thread_id)
                                .map(String::as_str)
                                .unwrap_or("Required series"),
                            number
                        ),
                        _ => "required issue".to_string(),
                    };
                    thread_reasons.push(format!("{origin}: waiting on {label}"));
                }
            }
            if self.frontiers.get(thread_id).copied().flatten().is_none() {
                thread_reasons.push("No available unread issue".to_string());
            }
            reasons.insert(*thread_id, thread_reasons);
        }
        reasons
    }
}

fn blocker_origin(gate: &BlockerGate, list_names: &HashMap<i32, &str>) -> String {
    if gate.kind == "prerequisite" {
        return if gate.origin == "reader" {
            "Reader prerequisite".to_string()
        } else {
            "Converted prerequisite".to_string()
        };
    }
    let kind = match gate.kind.as_str() {
        "strict_order" => "Strict order",
        "hold" => "Hold",
        "after_previous" => "Wait for previous",
        other => other,
    };
    let list = gate
        .list_id
        .and_then(|list_id| list_names.get(&list_id).copied())
        .unwrap_or("Reading List");
    format!("{kind} in {list}")
}

#[derive(Debug, Deserialize)]
struct PagePayload {
    auth: Option<AuthRow>,
    active_count: i32,
    filtered_count: i32,
    list_names: Vec<ListName>,
    rows: Vec<PageRow>,
}

#[allow(clippy::too_many_arguments)]
async fn query_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    preauthenticated: Option<i32>,
    projection: Option<&ReadingProjection>,
    search: &str,
    sort: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
    status: &str,
    browse: QueueBrowseFilter,
) -> Result<(Option<AuthRow>, i32, i32, Vec<ListName>, Vec<PageRow>), ApiError> {
    // The completed and excluded collections pass no projection and an empty
    // candidate list; their ordering never uses the blocked grouping.
    let blocked = blocked_order_expr("$7");
    let order = order_expression(sort, &blocked);
    let (cursor_sql, cursor_bindings) = cursor_clause(sort, cursor);
    let sql = build_threads_sql(status, &order, &cursor_sql, &blocked, browse);

    let expected_epoch = claims.expected_epoch()?;
    let candidates: Vec<i32> = projection
        .map(|projection| {
            let mut ids: Vec<i32> = projection.candidates.iter().copied().collect();
            ids.sort_unstable();
            ids
        })
        .unwrap_or_default();
    let mut params = vec![
        Param::Text(claims.username().to_string()),
        Param::Text(claims.jti().to_string()),
        Param::BigInt(expected_epoch),
        Param::Text(search.to_string()),
        Param::BigInt(page_size + 1),
        Param::OptionalInt(preauthenticated),
        Param::IntArray(candidates),
    ];
    params.extend(cursor_bindings);
    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        params.iter().map(Param::as_sql).collect();

    let connection = db::checkout(state).await?;
    PAGE_STATEMENTS_ISSUED.fetch_add(1, Ordering::Relaxed);
    let row = db::query_one_optional(state, connection, &sql, &bindings)
        .await?
        .ok_or_else(|| ApiError::Internal("Internal Server Error".to_string()))?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    let payload: PagePayload = serde_json::from_str(&payload).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Internal Server Error".to_string())
    })?;
    Ok((
        payload.auth,
        payload.active_count,
        payload.filtered_count,
        payload.list_names,
        payload.rows,
    ))
}

enum Param {
    Text(String),
    Int(i32),
    BigInt(i64),
    Bool(bool),
    IntArray(Vec<i32>),
    OptionalInt(Option<i32>),
}

impl Param {
    fn as_sql(&self) -> &(dyn tokio_postgres::types::ToSql + Sync) {
        match self {
            Param::Text(value) => value,
            Param::Int(value) => value,
            Param::BigInt(value) => value,
            Param::Bool(value) => value,
            Param::IntArray(value) => value,
            Param::OptionalInt(value) => value,
        }
    }
}

fn cursor_clause(sort: &str, cursor: Option<&QueueCursor>) -> (String, Vec<Param>) {
    let Some(cursor) = cursor else {
        return (String::new(), Vec::new());
    };
    match sort {
        "position" => {
            let blocked = cursor.values[0] == "1";
            let position: i32 = cursor.values[1].parse().unwrap_or(0);
            let id: i32 = cursor.values[2].parse().unwrap_or(0);
            (
                "AND (NOT $8::boolean OR (CASE WHEN $9::boolean \
                 THEN ({blocked}) AND (t.queue_position, t.id) > ($10::int, $11::int) \
                 ELSE (((NOT ({blocked})) AND (t.queue_position, t.id) > ($10::int, $11::int)) \
                 OR ({blocked})) END))"
                    .to_string(),
                vec![
                    Param::Bool(true),
                    Param::Bool(blocked),
                    Param::Int(position),
                    Param::Int(id),
                ],
            )
        }
        "title" => {
            let title = cursor.values[0].clone();
            let id: i32 = cursor.values[1].parse().unwrap_or(0);
            (
                "AND (NOT $8::boolean OR (t.title, t.id) > ($9::text, $10::int))".to_string(),
                vec![Param::Bool(true), Param::Text(title), Param::Int(id)],
            )
        }
        _ => {
            let created = cursor.values[0].clone();
            let id: i32 = cursor.values[1].parse().unwrap_or(0);
            (
                "AND (NOT $8::boolean OR t.created_at < ($9::text)::timestamptz \
                 OR (t.created_at = ($9::text)::timestamptz AND t.id < $10::int))"
                    .to_string(),
                vec![Param::Bool(true), Param::Text(created), Param::Int(id)],
            )
        }
    }
}

/// OpenAPI document for the v2 reader threads collection.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list_threads_documentation,
        create_thread_v2_documentation,
        get_thread_detail_v2_documentation,
        list_completed_threads_documentation,
        crate::thread_lifecycle::patch_thread_documentation,
        crate::thread_lifecycle::delete_thread_v2_documentation
    ),
    components(schemas(
        ThreadListItem,
        ThreadListResponse,
        ThreadDetailResponse,
        ThreadTag,
        ComicVineMappingHealth,
        QueueSeriesMetadata,
        crate::threads_maintenance::ThreadMaintenanceSummary,
        crate::threads_maintenance::ThreadMaintenanceIssue,
        crate::thread_lifecycle::ThreadCreateRequest,
        crate::thread_lifecycle::ThreadResponse,
        crate::thread_lifecycle::ThreadPatchRequest,
        crate::thread_lifecycle::ThreadPatchPrecondition
    )),
    modifiers(&ThreadsSecurityAddon)
)]
pub struct ThreadsApi;

struct ThreadsSecurityAddon;
impl utoipa::Modify for ThreadsSecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        if let Some(components) = openapi.components.as_mut() {
            components.add_security_scheme(
                "HTTPBearer",
                utoipa::openapi::security::SecurityScheme::Http(
                    utoipa::openapi::security::Http::new(
                        utoipa::openapi::security::HttpAuthScheme::Bearer,
                    ),
                ),
            );
        }
    }
}

/// Documentation-only operation used to emit the generated OpenAPI contract.
#[utoipa::path(
    get,
    path = "/api/v2/threads",
    tag = "threads",
    params(
        ("search" = Option<String>, Query, description = "Case-insensitive title search"),
        ("sort" = Option<String>, Query, description = "position, title, or created"),
        ("browse" = Option<String>, Query, description = "all, unmapped, or missing_cover issue-level maintenance filter"),
        ("page_size" = Option<i64>, Query, description = "1-200 rows per page (default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor")
    ),
    responses(
        (status = 200, description = "Owner-scoped active threads page", body = ThreadListResponse),
        (status = 400, description = "Invalid sort or page token"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid bounds, browse filter or retired collection_id")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub(crate) fn list_threads_documentation() {}

/// Documentation-only operation for the AIP-133 standard Create on the v2
/// threads collection (#5702). The handler lives in `thread_lifecycle` and
/// shares the write path; only the URL and the `Location` response
/// header differ.
#[utoipa::path(
    post,
    path = "/api/v2/threads",
    tag = "threads",
    description = "Create a thread at the end of the authenticated reader's queue. \
                   The created resource (including its stable `id`) is returned at 201 \
                   with a `Location` header naming the v2 collection member. The write \
                   preserves owner assignment, the five-second duplicate-merge guard and \
                   the Python validation envelope; it creates no Plan, dependency or issue rows.",
    request_body = crate::thread_lifecycle::ThreadCreateRequest,
    responses(
        (status = 201, description = "Created (or the duplicate created seconds earlier)", body = crate::thread_lifecycle::ThreadResponse),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Validation failed")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub(crate) fn create_thread_v2_documentation() {}

#[utoipa::path(get, path = "/api/v1/threads/{thread_id}", tag = "threads", params(("thread_id" = i32, Path, description = "Owned Thread identifier")), responses((status = 200, description = "Owned thread detail", body = ThreadDetailResponse), (status = 401, description = "Not authenticated"), (status = 404, description = "Thread not found")), security(("HTTPBearer" = [])))]
#[allow(dead_code)]
pub(crate) fn get_thread_detail_documentation() {}

#[utoipa::path(get, path = "/api/v2/threads/{thread_id}", tag = "threads", params(("thread_id" = i32, Path, description = "Owned Thread identifier")), responses((status = 200, description = "Owned thread detail", body = ThreadDetailResponse), (status = 401, description = "Not authenticated"), (status = 404, description = "Thread not found")), security(("HTTPBearer" = [])))]
#[allow(dead_code)]
pub(crate) fn get_thread_detail_v2_documentation() {}

#[utoipa::path(get, path = "/api/threads/{thread_id}", tag = "threads", params(("thread_id" = i32, Path, description = "Owned Thread identifier")), responses((status = 200, description = "Owned thread detail", body = ThreadDetailResponse), (status = 401, description = "Not authenticated"), (status = 404, description = "Thread not found")), security(("HTTPBearer" = [])))]
#[allow(dead_code)]
pub(crate) fn get_bare_thread_detail_documentation() {}

#[utoipa::path(
    get,
    path = "/api/v1/threads/completed/threads",
    tag = "threads",
    params(
        ("search" = Option<String>, Query, description = "Case-insensitive title search"),
        ("sort" = Option<String>, Query, description = "position, title, or created"),
        ("page_size" = Option<i64>, Query, description = "1-200 rows per page (default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor")
    ),
    responses(
        (status = 200, description = "Owner-scoped completed threads page", body = ThreadListResponse),
        (status = 400, description = "Invalid sort or page token"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid bounds")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub(crate) fn list_completed_threads_documentation() {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn thread_detail_contract_keeps_legacy_fields_and_defaults() {
        let detail = ThreadDetailResponse {
            id: 7,
            title: "Saga".to_string(),
            issues_remaining: 3,
            queue_position: 1,
            status: "active".to_string(),
            last_rating: None,
            last_activity_at: None,
            notes: None,
            is_test: false,
            is_blocked: false,
            blocking_reasons: Vec::new(),
            created_at: "2026-01-01 00:00:00.000000".to_string(),
            total_issues: Some(3),
            reading_progress: None,
            next_unread_issue_id: Some(9),
            next_unread_issue_number: Some("1".to_string()),
            manual_creator_credits: json!([]),
        };
        let value = serde_json::to_value(detail).expect("detail is serializable");
        for field in [
            "id",
            "title",
            "issues_remaining",
            "queue_position",
            "status",
            "last_rating",
            "last_activity_at",
            "notes",
            "is_test",
            "is_blocked",
            "blocking_reasons",
            "created_at",
            "total_issues",
            "reading_progress",
            "next_unread_issue_id",
            "next_unread_issue_number",
            "manual_creator_credits",
        ] {
            assert!(value.get(field).is_some(), "missing legacy field {field}");
        }
        assert!(
            value.get("format").is_none(),
            "retired format field must not be serialized"
        );
    }

    #[test]
    fn cursor_round_trip_binds_search_and_sort() {
        let cursor = QueueCursor {
            sort: "position".to_string(),
            search: "saga".to_string(),
            browse: QueueBrowseFilter::Unmapped,
            values: vec!["0".into(), "4".into(), "7".into()],
        };
        let token = encode_cursor(&cursor);
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped)
                .expect("valid cursor"),
            cursor
        );
        assert_eq!(
            decode_cursor(&token, "title", "saga", QueueBrowseFilter::Unmapped)
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort or browse filter"
        );
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::All)
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort or browse filter"
        );
    }

    #[test]
    fn cursor_rejects_malformed_values() {
        let token =
            URL_SAFE_NO_PAD.encode(br#"{"search":"","sort":"position","values":["2","1","2"]}"#);
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All)
                .unwrap_err()
                .detail(),
            "Invalid Queue page token values"
        );
        assert_eq!(
            decode_cursor("not-base64", "position", "", QueueBrowseFilter::All)
                .unwrap_err()
                .detail(),
            "Invalid Queue page token"
        );
    }

    #[test]
    fn series_metadata_uses_only_confirmed_values() {
        let documents = vec![json!({
            "start_year": "1995",
            "volume": {"name": "Uncanny X-Men"},
            "publisher": {"name": "Marvel"}
        })];
        let metadata = series_metadata(&documents, "X-Men").expect("metadata");
        assert_eq!(metadata.year, Some(1995));
        assert_eq!(metadata.volume.as_deref(), Some("Uncanny X-Men"));
        assert_eq!(metadata.publisher.as_deref(), Some("Marvel"));
        assert!(series_metadata(&[], "X-Men").is_none());
        // A confirmed volume that repeats the title is still real metadata.
        // Suppressing it made the Queue claim the volume was unknown (#5487).
        assert_eq!(
            series_metadata(&documents, "Uncanny X-Men")
                .expect("metadata")
                .volume
                .as_deref(),
            Some("Uncanny X-Men")
        );
    }

    #[test]
    fn run_label_prefers_a_specific_label_but_keeps_a_title_match() {
        let metadata = json!({
            "volume": {"name": "Superman"},
            "volume_name": "Superman (2023)",
            "name": "Superman"
        });
        let map = metadata.as_object().expect("object");
        // A more specific confirmed alias still wins over the title match.
        assert_eq!(
            run_label(map, "Superman").as_deref(),
            Some("Superman (2023)")
        );

        let only_title = json!({"volume": {"name": "Superman"}});
        let map = only_title.as_object().expect("object");
        assert_eq!(run_label(map, "superman").as_deref(), Some("Superman"));

        let whitespace = json!({"volume_name": "  Batman   Vol. 1  "});
        let map = whitespace.as_object().expect("object");
        assert_eq!(run_label(map, "Batman").as_deref(), Some("Batman Vol. 1"));

        let empty = json!({"volume": {"name": "   "}});
        assert!(run_label(empty.as_object().expect("object"), "Batman").is_none());
    }

    #[test]
    fn threads_openapi_documents_the_collection_read() {
        use utoipa::OpenApi;
        let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
        let operation = &document["paths"]["/api/v2/threads"]["get"];
        assert_eq!(operation["operationId"], "list_threads_documentation");
        let response = &operation["responses"]["200"]["content"]["application/json"]["schema"];
        assert_eq!(response["$ref"], "#/components/schemas/ThreadListResponse");
    }

    #[test]
    fn threads_openapi_documents_the_v2_standard_create() {
        use utoipa::OpenApi;
        let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
        let operation = &document["paths"]["/api/v2/threads"]["post"];
        assert_eq!(operation["operationId"], "create_thread_v2_documentation");
        assert_eq!(
            operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadCreateRequest"
        );
        assert_eq!(
            operation["responses"]["201"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadResponse"
        );
        assert!(
            operation["description"]
                .as_str()
                .is_some_and(|description| description.contains("Location")),
            "the 201 Location/name contract must be documented"
        );
        assert!(document["components"]["schemas"]["ThreadCreateRequest"].is_object());
        assert!(document["components"]["schemas"]["ThreadResponse"].is_object());
    }

    #[test]
    fn threads_openapi_documents_the_completed_collection_read() {
        use utoipa::OpenApi;
        let document = serde_json::to_value(ThreadsApi::openapi()).expect("threads OpenAPI");
        let operation = &document["paths"]["/api/v1/threads/completed/threads"]["get"];
        assert_eq!(
            operation["operationId"],
            "list_completed_threads_documentation"
        );
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ThreadListResponse"
        );
    }

    #[test]
    fn completed_position_sort_uses_created_cursor_order() {
        let requested_sort = "position";
        let effective_sort = if requested_sort == "position" {
            "created"
        } else {
            requested_sort
        };
        assert_eq!(effective_sort, "created");
        assert_eq!(cursor_clause(effective_sort, None).0, "");
    }

    /// Slice one named CTE body out of the assembled statement.
    fn cte_body<'a>(sql: &'a str, name: &str) -> &'a str {
        let after = sql
            .split_once(&format!("{name} AS ("))
            .unwrap_or_else(|| panic!("missing {name} CTE"))
            .1;
        after.split("\n),").next().expect("CTE terminator")
    }

    #[test]
    fn active_queue_rows_ranks_and_totals_share_one_membership_predicate() {
        let blocked = blocked_order_expr("$7");
        let order = order_expression("position", &blocked);
        let sql = build_threads_sql("active", &order, "", &blocked, QueueBrowseFilter::All);

        let ranked = cte_body(&sql, "ranked");
        let page = cte_body(&sql, "page");
        assert!(
            ranked.contains("AND t.queue_position >= 1"),
            "ranked rows must be queue members: {ranked}"
        );
        assert!(
            page.contains("AND t.queue_position >= 1"),
            "rendered rows must be queue members: {page}"
        );
        assert!(
            sql.contains("WHERE t.status = 'active' AND t.queue_position >= 1"),
            "totals must count exactly the rows the list renders"
        );
        for placeholder in [
            "{queue_membership}",
            "{order}",
            "{cursor}",
            "{blocked}",
            "{activity_timestamp}",
            "{created_timestamp}",
            "{tag_created_timestamp}",
            "{tag_updated_timestamp}",
        ] {
            assert!(
                !sql.contains(placeholder),
                "unexpanded SQL placeholder {placeholder}"
            );
        }
    }

    #[test]
    fn non_queue_collections_keep_their_own_membership() {
        let blocked = blocked_order_expr("$7");
        let order = order_expression("created", &blocked);
        for status in ["completed", "excluded"] {
            let sql = build_threads_sql(status, &order, "", &blocked, QueueBrowseFilter::All);
            let ranked = cte_body(&sql, "ranked");
            let page = cte_body(&sql, "page");
            assert!(
                !ranked.contains("t.queue_position >= 1"),
                "{status} rows are not queue members: {ranked}"
            );
            assert!(
                !page.contains("t.queue_position >= 1"),
                "{status} rows are not queue members: {page}"
            );
            assert!(
                sql.contains("WHERE FALSE"),
                "{status} totals must stay retired, not count queue slots"
            );
        }
    }

    #[test]
    fn every_thread_sort_ends_in_a_unique_id_tie_breaker() {
        let blocked = blocked_order_expr("$7");
        assert_eq!(
            order_expression("position", &blocked),
            format!("({blocked}), t.queue_position, t.id")
        );
        assert_eq!(order_expression("title", &blocked), "t.title, t.id");
        assert_eq!(
            order_expression("created", &blocked),
            "t.created_at DESC, t.id DESC"
        );
        for sort in ["position", "title", "created"] {
            let order = order_expression(sort, &blocked);
            assert!(
                order.contains("t.id"),
                "{sort} order must break ties by the unique thread id: {order}"
            );
        }
    }

    #[test]
    fn cursor_predicates_follow_the_same_total_sort_keys() {
        let (position_sql, _) = cursor_clause(
            "position",
            Some(&QueueCursor {
                sort: "position".to_string(),
                search: String::new(),
                browse: QueueBrowseFilter::All,
                values: vec!["0".into(), "4".into(), "7".into()],
            }),
        );
        assert!(
            position_sql.contains("(t.queue_position, t.id) > ($10::int, $11::int)"),
            "position cursor must continue after the full (position, id) key"
        );
        assert!(
            position_sql.contains("{blocked}"),
            "position cursor must respect blocked grouping"
        );

        let (title_sql, _) = cursor_clause(
            "title",
            Some(&QueueCursor {
                sort: "title".to_string(),
                search: String::new(),
                browse: QueueBrowseFilter::All,
                values: vec!["Saga".into(), "7".into()],
            }),
        );
        assert!(title_sql.contains("(t.title, t.id) > ($9::text, $10::int)"));

        let (created_sql, _) = cursor_clause(
            "created",
            Some(&QueueCursor {
                sort: "created".to_string(),
                search: String::new(),
                browse: QueueBrowseFilter::All,
                values: vec!["2026-01-01T00:00:00+00:00".into(), "7".into()],
            }),
        );
        assert!(created_sql.contains("t.created_at = ($9::text)::timestamptz AND t.id < $10::int"));
    }

    #[test]
    fn thread_page_position_uses_the_same_queue_membership() {
        let expression = display_position_expr("1", "t.id", "$1");
        assert!(
            expression.contains("AND t.queue_position >= 1"),
            "thread-page rank must match the Queue list's membership: {expression}"
        );
        assert!(
            expression.contains("ORDER BY (NOT (t.id = ANY($1::int[]))), t.queue_position, t.id"),
            "thread-page rank must use the Queue list's total order: {expression}"
        );
    }
}
