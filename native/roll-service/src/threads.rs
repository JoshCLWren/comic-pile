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
    db, option_inputs,
    threads_maintenance::{
        build_threads_sql, parse_tag_filter, QueueBrowseFilter, SetBinds, ThreadMaintenanceSummary,
    },
    threads_query_params::{ThreadBrowseParam, ThreadCollectionParam, ThreadSortParam},
    ApiError, AppState,
};
use axum::{
    extract::{Query, State},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use unicode_casefold::UnicodeCaseFold;

use self::queue_projection::PageFacts;
pub(crate) use self::queue_projection::ReadingProjection;
use self::thread_list_pages::{decode_stale_cursor, list_completed_page, list_stale_page};
use self::thread_upcoming::ThreadUpcomingSummary;

mod page_statement;
pub(crate) mod revalidation;
/// Filtered collection page readers (`collection=completed|excluded|stale`).
pub(crate) mod thread_list_pages;

pub use thread_list_pages::ThreadListResponse;
/// Evaluated reading order and page facts for the Queue (#7787).
pub(crate) mod queue_projection;
/// Upcoming-release projection shared by the Queue filter and series rows.
pub mod thread_upcoming;

/// Page-statement count for this module, so the focused parity test can prove
/// the default collection read is one issued statement including authentication.
pub static PAGE_STATEMENTS_ISSUED: AtomicU64 = AtomicU64::new(0);

const DEFAULT_PAGE_SIZE: i64 = 50;
/// Authoritative active-queue page-size ceiling. The handler, its error
/// text and the DB-backed HTTP bound test all derive from this one
/// constant, so a change here cannot silently drift from its pin.
pub const MAX_PAGE_SIZE: i64 = 200;

/// One tag visible to the reader.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ThreadTag {
    pub id: i32,
    pub name: String,
    pub normalized_name: String,
    pub scope: String,
    #[schema(required)]
    pub owner_user_id: Option<i32>,
    pub color: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Canonical mapping-health state of one queue row; `mapping_status` only ever
/// derives these five values from the stored issue-mapping counts (#5433).
#[derive(Debug, Clone, utoipa::ToSchema)]
#[schema(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum MappingHealthStatus {
    NotApplicable,
    FullyMapped,
    Partial,
    Unresolved,
    NeedsReview,
}

/// Compact confirmed ComicVine mapping health for one queue row.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ComicVineMappingHealth {
    #[schema(value_type = MappingHealthStatus)]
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
    /// Publication status and next solicited issue (#7404). Additive runtime
    /// field kept out of the committed contract until it can be regenerated
    /// with `pnpm run generate:api-contract`; the frontend narrows the
    /// generated type locally.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(ignore)]
    pub publication: Option<crate::series_publication::SeriesPublication>,
}

/// Reader-owned source that spawned a bulk exclusion group; the exclusion
/// handler accepts only these kinds (see `queue_exclusions.rs`).
#[derive(Debug, Clone, utoipa::ToSchema)]
#[schema(rename_all = "snake_case")]
#[allow(dead_code)]
pub enum ExclusionSourceKind {
    ReadingList,
    ReadingPlan,
    Crossover,
}

/// Bulk exclusion provenance attached to an excluded queue thread (#5435).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct QueueExclusionGroupRef {
    pub id: i32,
    #[schema(value_type = ExclusionSourceKind)]
    pub source_kind: String,
    pub source_id: Option<i32>,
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
    // Always serialized as `null` when unknown; the frontend list boundary
    // requires the key present (#6756).
    #[schema(required)]
    pub last_activity_at: Option<String>,
    pub is_blocked: bool,
    pub blocking_reasons: Vec<String>,
    pub total_issues: Option<i32>,
    pub next_unread_issue_number: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub comicvine_mapping: Option<ComicVineMappingHealth>,
    #[schema(value_type = Vec<crate::thread_lifecycle::ManualCreatorCredit>)]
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
    /// Future unread on-sale issues and their bounded rows (#6659). Absent
    /// when the thread has none; independent of mapping and reading-order state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upcoming: Option<ThreadUpcomingSummary>,
}

/// The legacy single-thread response retained for the v1 and bare aliases.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ThreadDetailResponse {
    pub id: i32,
    pub title: String,
    pub issues_remaining: i32,
    pub queue_position: i32,
    pub status: String,
    // Always serialized as `null` when unknown; the frontend detail boundary
    // requires the keys present (#6756).
    #[schema(required)]
    pub last_rating: Option<f64>,
    #[schema(required)]
    pub last_activity_at: Option<String>,
    #[schema(required)]
    pub notes: Option<String>,
    pub is_test: bool,
    pub is_blocked: bool,
    pub blocking_reasons: Vec<String>,
    pub created_at: String,
    pub total_issues: Option<i32>,
    pub reading_progress: Option<String>,
    pub next_unread_issue_id: Option<i32>,
    pub next_unread_issue_number: Option<String>,
    #[schema(value_type = Vec<crate::thread_lifecycle::ManualCreatorCredit>)]
    pub manual_creator_credits: Value,
    /// The owner marked this series' publishing run as finished (#6795).
    /// Only Roll's Finish Him! face reads it; `false` means unknown.
    pub publishing_run_complete: bool,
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
    /// Queue browse filter: `all`, `unmapped`, `missing_cover`, `upcoming`, `blocked`, or `ready`.
    pub browse: Option<String>,
    /// Comma-separated tag ids for the effective-tag Queue filter (#8277).
    /// Selected tags are OR-ed for inclusion; active collection only.
    pub tags: Option<String>,
    /// Collection selector: `active` (default), `completed`, `excluded`, or `stale`.
    pub collection: Option<String>,
    /// Stale horizon in days (stale collection only; default 30).
    pub days: Option<i64>,
    /// Retired v1 filter: reject it instead of silently changing its meaning.
    pub collection_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueueCursor {
    sort: String,
    search: String,
    browse: QueueBrowseFilter,
    /// The effective-tag selection the cursor was issued under (#8277). A
    /// cursor cannot continue a page chain under a different tag filter.
    tags: Vec<i32>,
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

pub(crate) fn encode_cursor(cursor: &QueueCursor) -> String {
    let mut payload = BTreeMap::new();
    payload.insert("sort", Value::String(cursor.sort.clone()));
    payload.insert("search", Value::String(cursor.search.clone()));
    payload.insert("browse", Value::String(cursor.browse.as_str().to_string()));
    payload.insert(
        "tags",
        Value::Array(
            cursor
                .tags
                .iter()
                .map(|tag_id| Value::from(i64::from(*tag_id)))
                .collect(),
        ),
    );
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
    tags: &[i32],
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
    // Tokens issued before the tag filter carry no `tags` key. They stay valid
    // only while no tag filter is applied, so a chain can never silently
    // continue under a selection it was not issued with (#8277).
    let cursor_tags: Vec<i32> = match object.get("tags") {
        None => {
            if !tags.is_empty() {
                return Err(bad_request(
                    "Queue page token does not match current search, sort, browse or tag filter",
                ));
            }
            Vec::new()
        }
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_i64()
                    .and_then(|id| i32::try_from(id).ok())
                    .ok_or_else(invalid)
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(invalid()),
    };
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
    if cursor_sort != sort
        || cursor_search != search
        || cursor_browse != browse
        || cursor_tags != tags
    {
        return Err(bad_request(
            "Queue page token does not match current search, sort, browse or tag filter",
        ));
    }
    Ok(QueueCursor {
        sort: cursor_sort.to_string(),
        search: cursor_search.to_string(),
        browse: cursor_browse,
        tags: cursor_tags,
        values,
    })
}

/// Resolve one Queue page size: the 50-row default, bounded to 1–200 rows
/// before any SQL runs, so a request can never ask for an unbounded page.
fn validated_page_size(page_size: Option<i64>) -> Result<i64, ApiError> {
    let page_size = page_size.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
        return Err(unprocessable(&format!(
            "page_size must be between 1 and {MAX_PAGE_SIZE}"
        )));
    }
    Ok(page_size)
}

/// Read one page of the authenticated reader's threads.
///
/// The default collection is the active queue. `collection=completed|excluded|stale`
/// selects the documented filtered reads. `order_by` is an alias for `sort`.
#[utoipa::path(
    get,
    path = "/api/v2/threads",
    tag = "threads",
    params(
        ("search" = Option<String>, Query, description = "Case-insensitive title search"),
        ("sort" = Option<ThreadSortParam>, Query, description = "position, title, or created"),
        ("order_by" = Option<ThreadSortParam>, Query, description = "Alias of sort (legacy parameter name)"),
        ("collection" = Option<ThreadCollectionParam>, Query, description = "active (default), completed, excluded, or stale"),
        ("days" = Option<i64>, Query, description = "Stale horizon in days (collection=stale only; 1-3650, default 30)"),
        ("browse" = Option<ThreadBrowseParam>, Query, description = "all, unmapped, missing_cover, upcoming, blocked, or ready Queue browse filter"),
        ("tags" = Option<String>, Query, description = "Comma-separated tag ids; selected tags are OR-ed for inclusion through direct, series and reading-list inheritance on unread queue content (active collection only; at most 20 ids)"),
        ("page_size" = Option<i64>, Query, description = "1-200 rows per page (default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor")
    ),
    responses(
        (status = 200, description = "Owner-scoped active threads page", body = ThreadListResponse),
        (status = 400, description = "Invalid sort, tag id or page token"),
        (status = 401, description = "Not authenticated"),
        (status = 422, description = "Invalid bounds, browse filter, tag filter scope or retired collection_id")
    ),
    security(("HTTPBearer" = []))
)]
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
        .unwrap_or(if collection == "active" {
            "position"
        } else {
            "created"
        });
    if !matches!(sort_raw, "position" | "title" | "created") {
        return Err(bad_request("sort must be one of: position, title, created"));
    }
    // Position has no meaning off the active queue; read it as created.
    let sort = if collection != "active" && sort_raw == "position" {
        "created"
    } else {
        sort_raw
    };

    let page_size = validated_page_size(query.page_size)?;
    let raw_search = query.search.as_deref();
    if raw_search.is_some_and(str::is_empty) {
        return Err(unprocessable("search must be at least 1 character"));
    }
    let search = normalize_search(raw_search);
    // The tag filter narrows the authoritative active Queue read. Reject it on
    // the other collections instead of silently changing their meaning (#8277).
    let tags = parse_tag_filter(query.tags.as_deref())?;
    if collection != "active" && !tags.is_empty() {
        return Err(unprocessable(
            "The tags filter applies to the active queue only",
        ));
    }

    match collection {
        "completed" => {
            // The tag filter is rejected off the active queue above, so this
            // collection always continues under an empty selection.
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_cursor(token, sort, &search, QueueBrowseFilter::All, &[]))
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
            // Bound the horizon before narrowing it to the `int4` bind
            // parameter.
            let days = crate::thread_lifecycle::validate_stale_days(
                query
                    .days
                    .unwrap_or(crate::thread_lifecycle::DEFAULT_STALE_DAYS),
            )?;
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_stale_cursor(token, sort, &search, days))
                .transpose()?;
            list_stale_page(
                &state,
                &claims,
                &search,
                sort,
                page_size,
                days,
                cursor.as_ref(),
            )
            .await
        }
        _ => {
            let browse = QueueBrowseFilter::parse(query.browse.as_deref())?;
            let cursor = query
                .page_token
                .as_deref()
                .filter(|token| !token.is_empty())
                .map(|token| decode_cursor(token, sort, &search, browse, &tags))
                .transpose()?;

            // Grouping, availability and frontier require the evaluated graph before
            // the page can be ordered or sliced.
            let user = crate::auth::authenticate_claims(&state, &claims).await?;
            let validated = option_inputs::compact::load_contained(&state, user).await?;
            let projection = ReadingProjection::build(&validated)?;
            let preauthenticated = Some(user.id());

            let (_auth, active_count, filtered_count, removed, list_names, rows) = query_page(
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
                &tags,
            )
            .await?;
            let mut rows = rows;
            let next_page_token = if rows.len() > page_size as usize {
                rows.truncate(page_size as usize);
                #[allow(clippy::expect_used)]
                let last = rows.last().expect("non-empty page");
                Some(encode_cursor(&QueueCursor {
                    sort: sort.to_string(),
                    search,
                    browse,
                    tags,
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

            let page = rows.iter().map(|row| row.id).collect();
            let facts = projection.page_facts(&state, user.id(), page).await?;
            let threads: Vec<ThreadListItem> = rows
                .into_iter()
                .map(|row| row.into_item(Some((&projection, &facts, &list_names))))
                .collect::<Result<Vec<_>, ApiError>>()?;

            Ok(Json(ThreadListResponse {
                threads,
                next_page_token,
                active_count,
                filtered_count: Some(filtered_count),
                excluded_count: Some(removed),
            }))
        }
    }
}

/// Read one owned thread using the exact ThreadDetail wire contract.
#[utoipa::path(get, path = "/api/v2/threads/{thread_id}", tag = "threads", params(("thread_id" = i32, Path, description = "Owned Thread identifier")), responses((status = 200, description = "Owned thread detail", body = ThreadDetailResponse), (status = 401, description = "Not authenticated"), (status = 404, description = "Thread not found")), security(("HTTPBearer" = [])))]
pub async fn get_thread_detail(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    axum::extract::Path(thread_id): axum::extract::Path<i32>,
) -> Result<Json<ThreadDetailResponse>, ApiError> {
    // The detail must rank by the same blocked expression as the Queue list so
    // the two views give the same position for the same thread.
    let user = crate::auth::authenticate_claims(&state, &claims).await?;
    let validated = option_inputs::compact::load_contained(&state, user).await?;
    let projection = ReadingProjection::build(&validated)?;
    let frontier = projection.frontiers.get(&thread_id).copied().flatten();
    let mut candidates: Vec<i32> = projection.candidates.iter().copied().collect();
    candidates.sort_unstable();
    let position = display_position_expr("(SELECT user_id FROM auth)", "$4", "$5");
    let sql = format!(
        "WITH auth AS (
                 SELECT u.id AS user_id
                 FROM users u
                 WHERE u.username = $1
                   AND COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) <= $3
                   AND NOT EXISTS (SELECT 1 FROM revoked_tokens r WHERE r.jti = $2)
         )
         SELECT t.id, t.title,
                CASE WHEN t.total_issues IS NULL
                     THEN t.issues_remaining ELSE visible.unread END,
                t.queue_position,
                t.status, t.last_rating,
                to_char(t.last_activity_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                t.notes, t.is_test, t.is_blocked,
                to_char(t.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                CASE WHEN t.total_issues IS NULL
                     THEN t.total_issues ELSE visible.total END,
                CASE WHEN t.total_issues IS NULL
                     THEN t.reading_progress
                     WHEN visible.unread = 0 THEN 'completed'
                     WHEN visible.unread = visible.total THEN 'not_started'
                     ELSE 'in_progress' END,
                CASE WHEN t.total_issues IS NULL
                     THEN t.next_unread_issue_id ELSE visible.next_id END,
                public.thread_manual_credits_json(t.id)::text,
                CASE WHEN t.total_issues IS NULL
                     THEN (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id)
                     ELSE (SELECT i.issue_number FROM issues i WHERE i.id = visible.next_id) END,
                {position} AS computed_position,
                t.publishing_run_complete,
                (SELECT i.issue_number FROM issues i
                 WHERE i.id = $6::int AND i.thread_id = t.id) AS frontier_number
         FROM threads t
         JOIN auth ON auth.user_id = t.user_id
         LEFT JOIN LATERAL (
             SELECT count(*)::int AS total,
                    (count(*) FILTER (WHERE i.status = 'unread'))::int AS unread,
                    (
                        SELECT i2.id FROM issues i2
                        WHERE i2.thread_id = t.id
                          AND i2.status = 'unread'
                          AND i2.merged_into_issue_id IS NULL
                        ORDER BY i2.position, i2.id LIMIT 1
                    ) AS next_id
             FROM issues i
             WHERE i.thread_id = t.id AND i.merged_into_issue_id IS NULL
         ) visible ON TRUE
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
                &frontier,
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

    // Use the exact same active frontier as Queue, even while it is
    // blocked. Historical/non-queue rows keep their stored display fields.
    let status: String = row.get(4);
    let (next_unread_issue_id, next_unread_issue_number) =
        if status == "active" && stored_position > 0 {
            (frontier, row.get(18))
        } else {
            (row.get(13), row.get(15))
        };

    Ok(Json(ThreadDetailResponse {
        id: row.get(0),
        title: row.get(1),
        issues_remaining: row.get(2),
        queue_position,
        status,
        last_rating: row.get(5),
        last_activity_at: row.get(6),
        notes: row.get(7),
        is_test: row.get(8),
        is_blocked,
        blocking_reasons: Vec::new(),
        created_at: row.get(10),
        total_issues: row.get(11),
        reading_progress: row.get(12),
        next_unread_issue_id,
        next_unread_issue_number,
        manual_creator_credits: row
            .get::<_, Option<String>>(14)
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .unwrap_or_else(|| Value::Array(Vec::new())),
        publishing_run_complete: row.get(17),
    }))
}

/// Read one validated page of the authenticated reader's excluded threads.
///
/// Mirrors `thread_service.list_excluded_threads`: `position` has no meaning
/// off the active queue and is read as `created`, excluded rows hold no live
/// Queue ordinal (their `queue_position` is zero), and `active_count` is the
/// schema default of zero. Parameter validation (`search`, `sort`, `page_size`)
/// is the caller's responsibility (`list_threads` with `collection=excluded`).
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
    // The excluded shelf has no tag filter surface (#8277 scopes the filter to
    // the active queue), so it always continues under an empty selection.
    let cursor = page_token
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, &search, QueueBrowseFilter::All, &[]))
        .transpose()?;
    let (auth, _active_count, _filtered_count, _excluded_count, _list_names, rows) = query_page(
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
        &[],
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
                tags: Vec::new(),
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
            row.into_item(None)
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    attach_queue_exclusion_groups(state, claims, &mut threads).await?;
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
        excluded_count: None,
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
            "SELECT t.id, g.id, g.source_kind, g.reading_list_id, g.source_name \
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

pub(crate) fn validate_auth(
    claims: &VerifiedAccessClaims,
    auth: &Option<AuthRow>,
) -> Result<(), ApiError> {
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
pub(crate) struct AuthRow {
    password_epoch: i64,
    revoked: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ListName {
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
pub(crate) struct PageRow {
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
    series_publication: Option<crate::series_publication::PublicationRow>,
    health: Option<MappingHealthRow>,
    series_cover_image_url: Option<String>,
    maintenance: Option<ThreadMaintenanceSummary>,
}

impl PageRow {
    pub(crate) fn into_item(
        self,
        order: Option<(&ReadingProjection, &PageFacts, &[ListName])>,
    ) -> Result<ThreadListItem, ApiError> {
        let mut is_blocked = self.is_blocked;
        let mut blocking_reasons = Vec::new();
        let mut issues_remaining = self.issues_remaining;
        let mut next_unread_issue_number = self.next_issue_number;
        if let Some((projection, facts, list_names)) = order {
            is_blocked = !projection.candidates.contains(&self.id);
            blocking_reasons = projection.reasons(self.id, facts, list_names);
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
            issues_remaining = facts.unread_counts.get(&self.id).copied().unwrap_or(0);
            next_unread_issue_number = projection.next_issue_number(self.id, facts);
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
            series_metadata: series_metadata(
                &self.series_documents,
                &self.title,
                self.series_publication.as_ref(),
            ),
            queue_exclusion_group: None,
            series_cover_image_url: self.series_cover_image_url,
            maintenance: self.maintenance,
            upcoming: order.and_then(|(_, facts, _)| facts.upcoming.get(&self.id).cloned()),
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

fn series_metadata(
    documents: &[Value],
    title: &str,
    publication: Option<&crate::series_publication::PublicationRow>,
) -> Option<QueueSeriesMetadata> {
    let metadata = documents.first()?.as_object()?;
    Some(QueueSeriesMetadata {
        year: publication_year(metadata),
        volume: run_label(metadata, title),
        publisher: publisher(metadata),
        publication: publication.and_then(crate::series_publication::publication_display),
    })
}

#[derive(Debug, Deserialize)]
struct PagePayload {
    auth: Option<AuthRow>,
    active_count: i32,
    filtered_count: i32,
    excluded_count: i32,
    list_names: Vec<ListName>,
    rows: Vec<PageRow>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_page(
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
    tags: &[i32],
) -> Result<(Option<AuthRow>, i32, i32, i32, Vec<ListName>, Vec<PageRow>), ApiError> {
    let expected_epoch = claims.expected_epoch()?;
    let candidates: Vec<i32> = projection
        .map(|projection| {
            let mut ids: Vec<i32> = projection.candidates.iter().copied().collect();
            ids.sort_unstable();
            ids
        })
        .unwrap_or_default();
    // Only the upcoming browse filter selects on this set. Every other view
    // binds an empty array so the shared no-op predicate never narrows the
    // Queue (the complete summary still rides each row for its badge).
    let upcoming_thread_ids: Vec<i32> = match (browse, projection, preauthenticated) {
        (QueueBrowseFilter::Upcoming, Some(projection), Some(user_id)) => {
            projection.upcoming_thread_ids(state, user_id).await?
        }
        _ => Vec::new(),
    };
    // Only the blocked browse filter selects on this set. It excludes series
    // without a next issue, which belong in neither Blocked nor Ready.
    let blocked_thread_ids: Vec<i32> = match (browse, projection) {
        (QueueBrowseFilter::Blocked, Some(projection)) => projection.blocked_thread_ids.clone(),
        _ => Vec::new(),
    };
    let owner = page_statement::PageOwner {
        claims,
        expected_epoch,
        preauthenticated,
        candidates,
        upcoming_thread_ids,
        blocked_thread_ids,
        tag_ids: tags.to_vec(),
    };
    let (sql, params) =
        page_statement::prepare(owner, search, sort, page_size, cursor, status, browse);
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
        payload.excluded_count,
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

/// Component schemas and the bearer scheme for the v2 reader threads
/// collection. The operations themselves are registered from their handlers by
/// [`contract_routes`] and its `thread_lifecycle` counterpart (#6756).
#[derive(utoipa::OpenApi)]
#[openapi(
    components(schemas(
        ThreadListItem,
        ThreadListResponse,
        ThreadDetailResponse,
        ThreadTag,
        ComicVineMappingHealth,
        QueueSeriesMetadata,
        crate::threads_maintenance::ThreadMaintenanceSummary,
        crate::threads_maintenance::ThreadMaintenanceIssue,
        crate::threads::thread_upcoming::ThreadUpcomingSummary,
        crate::threads::thread_upcoming::ThreadUpcomingIssue,
        crate::thread_lifecycle::ManualCreatorCreditRequest,
        crate::thread_lifecycle::ThreadCreateRequest,
        crate::thread_lifecycle::ThreadResponse,
        crate::thread_lifecycle::ThreadPatchRequest,
        crate::thread_lifecycle::ThreadPatchPrecondition,
        ThreadSortParam,
        ThreadCollectionParam,
        ThreadBrowseParam
    )),
    modifiers(&ThreadsSecurityAddon)
)]
pub struct ThreadsApi;

/// Mounts the documented thread reads from their annotated handlers, so the
/// served route and the published contract come from one declaration (#6756).
/// The unversioned `GET /api/threads/{thread_id}` alias shares the detail
/// handler and stays a plain route; a handler can carry only one path.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new()
        .routes(utoipa_axum::routes!(list_threads))
        .routes(utoipa_axum::routes!(get_thread_detail))
}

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
            publishing_run_complete: false,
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
    fn page_size_defaults_to_50_and_rejects_outside_1_to_200() {
        assert_eq!(validated_page_size(None).expect("default page"), 50);
        assert_eq!(validated_page_size(Some(1)).expect("at lower bound"), 1);
        assert_eq!(validated_page_size(Some(200)).expect("at upper bound"), 200);
        for invalid in [0, -1, 201, i64::MAX] {
            let error =
                validated_page_size(Some(invalid)).expect_err("out-of-range page size is rejected");
            assert_eq!(error.detail(), "page_size must be between 1 and 200");
        }
    }

    #[test]
    fn cursor_round_trip_binds_search_sort_and_tag_filter() {
        let cursor = QueueCursor {
            sort: "position".to_string(),
            search: "saga".to_string(),
            browse: QueueBrowseFilter::Unmapped,
            tags: vec![3, 7],
            values: vec!["0".into(), "4".into(), "7".into()],
        };
        let token = encode_cursor(&cursor);
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[3, 7])
                .expect("valid cursor"),
            cursor
        );
        assert_eq!(
            decode_cursor(&token, "title", "saga", QueueBrowseFilter::Unmapped, &[3, 7])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::All, &[3, 7])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        // A different tag selection cannot continue the same chain (#8277).
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[3])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        assert_eq!(
            decode_cursor(&token, "position", "saga", QueueBrowseFilter::Unmapped, &[])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
    }

    #[test]
    fn cursor_tag_context_stays_backward_compatible_for_unfiltered_tokens() {
        // Tokens issued before the tag filter carry no `tags` key. They remain
        // valid only while no tag filter is applied.
        let token = URL_SAFE_NO_PAD
            .encode(br#"{"search":"","sort":"position","browse":"all","values":["0","4","7"]}"#);
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[])
                .expect("legacy token without a tag filter"),
            QueueCursor {
                sort: "position".to_string(),
                search: String::new(),
                browse: QueueBrowseFilter::All,
                tags: Vec::new(),
                values: vec!["0".into(), "4".into(), "7".into()],
            }
        );
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[3])
                .unwrap_err()
                .detail(),
            "Queue page token does not match current search, sort, browse or tag filter"
        );
        // A current token always carries its selection, even when empty.
        let cursor = QueueCursor {
            sort: "position".to_string(),
            search: String::new(),
            browse: QueueBrowseFilter::All,
            tags: Vec::new(),
            values: vec!["0".into(), "4".into(), "7".into()],
        };
        let encoded = encode_cursor(&cursor);
        let payload: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).unwrap())
                .unwrap();
        assert_eq!(payload["tags"], json!([]));
    }

    #[test]
    fn cursor_rejects_malformed_values() {
        let token =
            URL_SAFE_NO_PAD.encode(br#"{"search":"","sort":"position","values":["2","1","2"]}"#);
        assert_eq!(
            decode_cursor(&token, "position", "", QueueBrowseFilter::All, &[])
                .unwrap_err()
                .detail(),
            "Invalid Queue page token values"
        );
        assert_eq!(
            decode_cursor("not-base64", "position", "", QueueBrowseFilter::All, &[])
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
        let metadata = series_metadata(&documents, "X-Men", None).expect("metadata");
        assert_eq!(metadata.year, Some(1995));
        assert_eq!(metadata.volume.as_deref(), Some("Uncanny X-Men"));
        assert_eq!(metadata.publisher.as_deref(), Some("Marvel"));
        assert!(metadata.publication.is_none());
        assert!(series_metadata(&[], "X-Men", None).is_none());
        // A confirmed volume that repeats the title is still real metadata.
        // Suppressing it made the Queue claim the volume was unknown (#5487).
        assert_eq!(
            series_metadata(&documents, "Uncanny X-Men", None)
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
        let document =
            serde_json::to_value(contract_routes().into_openapi()).expect("threads OpenAPI");
        let operation = &document["paths"]["/api/v2/threads"]["get"];
        assert_eq!(operation["operationId"], "list_threads");
        let response = &operation["responses"]["200"]["content"]["application/json"]["schema"];
        assert_eq!(response["$ref"], "#/components/schemas/ThreadListResponse");
    }

    #[test]
    fn threads_openapi_documents_the_v2_standard_create() {
        let document =
            serde_json::to_value(crate::openapi::canonical_openapi()).expect("canonical OpenAPI");
        let operation = &document["paths"]["/api/v2/threads"]["post"];
        assert_eq!(operation["operationId"], "create_thread_v2");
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

    /// #6756: every live v2 thread operation is registered from its annotated
    /// handler, so the served router and the published contract cannot drift.
    #[test]
    fn thread_operations_are_registered_from_their_handlers() {
        let reads = serde_json::to_value(contract_routes().into_openapi()).expect("reads");
        let writes =
            serde_json::to_value(crate::thread_lifecycle::contract_routes().into_openapi())
                .expect("writes");
        for (document, path, method, operation_id) in [
            (&reads, "/api/v2/threads", "get", "list_threads"),
            (
                &reads,
                "/api/v2/threads/{thread_id}",
                "get",
                "get_thread_detail",
            ),
            (&writes, "/api/v2/threads", "post", "create_thread_v2"),
            (
                &writes,
                "/api/v2/threads/{thread_id}",
                "patch",
                "patch_thread",
            ),
            (
                &writes,
                "/api/v2/threads:checkDuplicates",
                "post",
                "check_duplicates",
            ),
            (
                &writes,
                "/api/v2/reading-order-groups:resolveMemberships",
                "post",
                "dependency_groups_v2_resolve_memberships",
            ),
        ] {
            let operation = &document["paths"][path][method];
            assert_eq!(operation["operationId"], operation_id, "{method} {path}");
            assert_eq!(
                operation["security"],
                json!([{"HTTPBearer": []}]),
                "{method} {path}"
            );
        }
        let operations = |document: &serde_json::Value| {
            document["paths"]
                .as_object()
                .expect("paths")
                .values()
                .map(|item| item.as_object().expect("path item").len())
                .sum::<usize>()
        };
        assert_eq!(operations(&reads), 2, "no undeclared thread read");
        assert_eq!(
            operations(&writes),
            4,
            "no undeclared thread lifecycle contract operation"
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
        let sql = build_threads_sql(
            "active",
            &order,
            "",
            &blocked,
            QueueBrowseFilter::All,
            crate::threads_maintenance::SetBinds {
                upcoming: "$8",
                blocked: "$9",
                tags: "$10",
            },
        );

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
            "{tag_filter}",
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
            let sql = build_threads_sql(
                status,
                &order,
                "",
                &blocked,
                QueueBrowseFilter::All,
                crate::threads_maintenance::SetBinds {
                    upcoming: "$8",
                    blocked: "$9",
                    tags: "$10",
                },
            );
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
                tags: Vec::new(),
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
                tags: Vec::new(),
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
                tags: Vec::new(),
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
