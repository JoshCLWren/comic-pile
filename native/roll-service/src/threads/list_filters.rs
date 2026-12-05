//! Documented filtered collections on the canonical v2 Thread List (#5971).
//!
//! `GET /api/v2/threads` is the standard AIP-132 collection read. Besides the
//! default active Queue it exposes `completed`, `stale` and `excluded`
//! collections, so the first-party UI never has to call the legacy
//! `/api/v1/threads/completed`, `/excluded` or `/stale` reads:
//!
//! * `completed` and `excluded` reuse the bounded page/token contract and the
//!   same owner-scoped projection as the active Queue.
//! * `stale` uses its own stable `(last_activity_at, id)` keyset cursor and the
//!   canonical eligibility projection. Stored `threads.is_blocked` is never
//!   consulted: a thread is stale only when the evaluator reports no blocker,
//!   matching the retained v1 read (`canonical_available_ids`).
//! * `excluded` enumerates the authoritative queue-exclusion state: a thread
//!   is excluded only when the exclusion resource moved it off the queue
//!   (`status = 'excluded'`). A plain `status != 'active'` filter is different
//!   because it also mixes in completed threads, which can never be excluded.
//!
//! `order_by` is the documented alias of the legacy `sort` parameter. The
//! parent-contract spelling `filter` is accepted as an alias of `collection`.

use super::{
    attach_queue_exclusion_groups, bad_request, blocked_order_expr, decode_cursor, encode_cursor,
    iso_timestamp, normalize_search, query_page, unprocessable, validate_auth, PagePayload, Param,
    QueueCursor, ReadingProjection, ThreadListQuery, ThreadListResponse, DEFAULT_PAGE_SIZE,
    MAX_PAGE_SIZE, PAGE_STATEMENTS_ISSUED, THREADS_SQL_PREFIX,
};
use crate::{auth::VerifiedAccessClaims, db, option_inputs, reading_eligibility, ApiError, AppState};
use axum::Json;
use std::sync::atomic::Ordering;

/// Stale collection default, matching the retained v1 read.
const STALE_DEFAULT_PAGE_SIZE: i64 = 200;
const STALE_DEFAULT_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ThreadCollection {
    Active,
    Completed,
    Stale,
    Excluded,
}

/// Resolve the collection selector, accepting the parent-contract `filter`
/// alias. Supplying both names is allowed only when they agree.
pub(super) fn parse_collection(
    collection: Option<&str>,
    filter: Option<&str>,
) -> Result<ThreadCollection, ApiError> {
    if let (Some(collection), Some(filter)) = (collection, filter) {
        if !collection.eq_ignore_ascii_case(filter) {
            return Err(bad_request("collection and filter must agree"));
        }
    }
    match collection
        .or(filter)
        .unwrap_or("active")
        .to_ascii_lowercase()
        .as_str()
    {
        "active" => Ok(ThreadCollection::Active),
        "completed" => Ok(ThreadCollection::Completed),
        "stale" => Ok(ThreadCollection::Stale),
        "excluded" => Ok(ThreadCollection::Excluded),
        _ => Err(bad_request(
            "collection must be one of: active, completed, stale, excluded",
        )),
    }
}

/// Resolve `sort` with its documented `order_by` alias.
pub(super) fn resolve_sort<'a>(
    sort: Option<&'a str>,
    order_by: Option<&'a str>,
    default: &'a str,
) -> Result<&'a str, ApiError> {
    let resolved = match (sort, order_by) {
        (Some(sort), Some(order_by)) if sort != order_by => {
            return Err(bad_request("sort and order_by must agree"));
        }
        (Some(sort), _) => sort,
        (_, Some(order_by)) => order_by,
        _ => default,
    };
    if matches!(resolved, "position" | "title" | "created") {
        Ok(resolved)
    } else {
        Err(bad_request("sort must be one of: position, title, created"))
    }
}

/// Dispatch a non-active collection read.
pub(super) async fn list_collection(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    collection: ThreadCollection,
    query: &ThreadListQuery,
) -> Result<Json<ThreadListResponse>, ApiError> {
    match collection {
        ThreadCollection::Active => unreachable!("active is handled by list_threads"),
        ThreadCollection::Completed => {
            list_status_page(state, claims, query, "completed", "created").await
        }
        ThreadCollection::Excluded => {
            list_status_page(state, claims, query, "excluded", "created").await
        }
        ThreadCollection::Stale => list_stale_page(state, claims, query).await,
    }
}

fn checked_search(raw: Option<&str>) -> Result<String, ApiError> {
    if raw.is_some_and(str::is_empty) {
        return Err(unprocessable("search must be at least 1 character"));
    }
    Ok(normalize_search(raw))
}

fn checked_page_size(raw: Option<i64>, default: i64) -> Result<i64, ApiError> {
    let page_size = raw.unwrap_or(default);
    if (1..=MAX_PAGE_SIZE).contains(&page_size) {
        Ok(page_size)
    } else {
        Err(unprocessable("page_size must be between 1 and 200"))
    }
}

fn cursor_timestamp(value: &str) -> String {
    value
        .strip_suffix('Z')
        .map(|value| format!("{value}+00:00"))
        .unwrap_or_else(|| value.to_string())
}

/// Bounded `completed` / `excluded` page. Position has no meaning off the
/// active queue, so both collections read it as `created`, matching the v1
/// reads they replace.
async fn list_status_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    query: &ThreadListQuery,
    status: &str,
    default_sort: &str,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let requested = resolve_sort(query.sort.as_deref(), query.order_by.as_deref(), default_sort)?;
    let sort = if requested == "position" {
        "created"
    } else {
        requested
    };
    let page_size = checked_page_size(query.page_size, DEFAULT_PAGE_SIZE)?;
    let search = checked_search(query.search.as_deref())?;
    let cursor = query
        .page_token
        .as_deref()
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, &search))
        .transpose()?;
    let (auth, _active_count, filtered_count, _list_names, mut rows) = query_page(
        state,
        claims,
        None,
        None,
        &search,
        sort,
        page_size,
        cursor.as_ref(),
        status,
    )
    .await?;
    validate_auth(claims, &auth)?;

    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: sort.to_string(),
                search: search.clone(),
                values: match sort {
                    "title" => vec![last.title.clone(), last.id.to_string()],
                    _ => vec![cursor_timestamp(&last.created_at), last.id.to_string()],
                },
            })
        })
    } else {
        None
    };
    let mut threads = rows
        .into_iter()
        .map(|row| row.into_item(None, None))
        .collect::<Result<Vec<_>, ApiError>>()?;
    if status == "excluded" {
        for thread in &mut threads {
            thread.queue_position = 0;
        }
        attach_queue_exclusion_groups(state, claims, &mut threads).await?;
    }
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: Some(filtered_count),
    }))
}

/// Stable keyset over `(last_activity_at, id)` in NULLS FIRST order.
fn stale_cursor_clause(cursor: Option<&QueueCursor>) -> (String, Vec<Param>) {
    let Some(cursor) = cursor else {
        return (String::new(), Vec::new());
    };
    let last_activity = cursor.values[0].clone();
    let id: i32 = cursor.values[1].parse().unwrap_or(0);
    // `$9` is the always-true guard the other cursors use so the placeholder
    // numbering stays stable whether or not the cursor row had a timestamp.
    let sql = if last_activity.is_empty() {
        "AND (NOT $9::boolean OR ((t.last_activity_at IS NULL AND t.id > $11::int) \
         OR t.last_activity_at IS NOT NULL))"
            .to_string()
    } else {
        "AND (NOT $9::boolean OR (t.last_activity_at IS NOT NULL \
         AND (t.last_activity_at > ($10::text)::timestamptz \
         OR (t.last_activity_at = ($10::text)::timestamptz AND t.id > $11::int))))"
            .to_string()
    };
    (
        sql,
        vec![Param::Bool(true), Param::Text(last_activity), Param::Int(id)],
    )
}

/// Reuse the shared page projection with the stale membership predicate.
fn stale_sql(cursor_sql: &str, blocked: &str) -> String {
    let stale = "t.id = ANY($7::int[]) \
                 AND (t.last_activity_at < NOW() - make_interval(days => $8::int) \
                      OR t.last_activity_at IS NULL)";
    let page_predicate = format!("AND {stale}");
    let active_where = "t.status = 'active' AND t.queue_position >= 1".to_string();
    let filtered_where =
        format!("t.status = 'active' AND {stale} AND ($4 = '' OR t.title ILIKE '%' || $4 || '%')");
    assemble_threads_sql(
        "active",
        "t.last_activity_at ASC NULLS FIRST, t.id",
        cursor_sql,
        blocked,
        // The display rank stays the canonical active-queue ordinal; a stale
        // active thread that holds no queue slot is listed with position 0.
        "AND t.queue_position >= 1",
        "",
        &page_predicate,
        &active_where,
        &filtered_where,
        "COALESCE(p.display_position, p.queue_position)",
    )
}

/// Read one stale page with stable keyset pagination and the canonical
/// eligibility projection.
async fn list_stale_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    query: &ThreadListQuery,
) -> Result<Json<ThreadListResponse>, ApiError> {
    if query.sort.is_some() || query.order_by.is_some() {
        return Err(bad_request(
            "sort and order_by are not supported for the stale collection",
        ));
    }
    let days = query.days.unwrap_or(STALE_DEFAULT_DAYS);
    if !(1..=3650).contains(&days) {
        return Err(unprocessable("days must be between 1 and 3650"));
    }
    let page_size = checked_page_size(query.page_size, STALE_DEFAULT_PAGE_SIZE)?;
    let search = checked_search(query.search.as_deref())?;
    let user = crate::auth::authenticate_claims(state, claims).await?;
    let validated = option_inputs::load_option_inputs_contained(state, user).await?;
    // Staleness is not an offer: threads without a next unread issue are still
    // stale candidates. Only authentic graph blockers remove a thread, exactly
    // like the retained v1 read, and stored `is_blocked` never participates.
    let mut candidates: Vec<i32> = reading_eligibility::evaluate(&validated)?
        .into_iter()
        .filter(|(_, state)| state.blockers.is_empty())
        .map(|(id, _)| id)
        .collect();
    candidates.sort_unstable();
    let projection = ReadingProjection::build(&validated)?;

    let cursor_sort = format!("stale:{days}");
    let cursor = query
        .page_token
        .as_deref()
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, &cursor_sort, &search))
        .transpose()?;
    let (auth, active_count, filtered_count, list_names, mut rows) = query_stale_page(
        state,
        claims,
        &search,
        page_size,
        cursor.as_ref(),
        days,
        &candidates,
    )
    .await?;
    validate_auth(claims, &auth)?;

    let next_page_token = if rows.len() > page_size as usize {
        rows.truncate(page_size as usize);
        rows.last().map(|last| {
            encode_cursor(&QueueCursor {
                sort: cursor_sort.clone(),
                search: search.clone(),
                values: vec![
                    last.last_activity_at.clone().unwrap_or_default(),
                    last.id.to_string(),
                ],
            })
        })
    } else {
        None
    };
    let reasons = projection.reasons(&list_names);
    let mut threads = rows
        .into_iter()
        .map(|row| row.into_item(Some(&projection), Some(&reasons)))
        .collect::<Result<Vec<_>, ApiError>>()?;
    // Every returned row passed `blockers.is_empty()`, so the stale view never
    // reports a stored flag or a gate as a blocker.
    for thread in &mut threads {
        thread.is_blocked = false;
        thread.blocking_reasons.clear();
    }
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count,
        filtered_count: Some(filtered_count),
    }))
}

#[allow(clippy::too_many_arguments)]
async fn query_stale_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    page_size: i64,
    cursor: Option<&QueueCursor>,
    days: i64,
    candidates: &[i32],
) -> Result<
    (
        Option<super::AuthRow>,
        i32,
        i32,
        Vec<super::ListName>,
        Vec<super::PageRow>,
    ),
    ApiError,
> {
    let blocked = blocked_order_expr("$7");
    let (cursor_sql, cursor_bindings) = stale_cursor_clause(cursor);
    let sql = stale_sql(&cursor_sql, &blocked);
    let expected_epoch = claims.expected_epoch()?;
    let mut params = vec![
        Param::Text(claims.username().to_string()),
        Param::Text(claims.jti().to_string()),
        Param::BigInt(expected_epoch),
        Param::Text(search.to_string()),
        Param::BigInt(page_size + 1),
        Param::OptionalInt(None),
        Param::IntArray(candidates.to_vec()),
        Param::Int(days as i32),
    ];
    params.extend(cursor_bindings);
    let bindings: Vec<&(dyn tokio_postgres::types::ToSql + Sync)> =
        params.iter().map(Param::as_sql).collect();

    let connection = db::checkout(state).await?;
    PAGE_STATEMENTS_ISSUED.fetch_add(1, Ordering::Relaxed);
    let _ = state;
    let row = match connection.query_opt(&sql, &bindings).await {
        Ok(row) => row,
        Err(error) => {
            eprintln!("STALE RAW SQL ERROR: {error:?}\nSQL: {sql}");
            return Err(ApiError::Internal("Internal Server Error".to_string()));
        }
    }
    .ok_or_else(|| ApiError::Internal("Internal Server Error".to_string()))?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    let payload: PagePayload = serde_json::from_str(&payload).map_err(|error| {
        tracing::debug!(
            error_kind = crate::error_kind(&error),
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

/// Assemble the shared page statement for the active, completed or excluded
/// collections. Kept pure so the membership/totals contract stays testable.
pub(super) fn build_threads_sql(
    status: &str,
    order: &str,
    cursor_sql: &str,
    blocked: &str,
) -> String {
    let search = "($4 = '' OR t.title ILIKE '%' || $4 || '%')";
    let status_clause = format!("t.status = '{status}'");
    let active_where = if status == "active" {
        format!("{status_clause} AND t.queue_position >= 1")
    } else {
        "FALSE".to_string()
    };
    let filtered_where = if queue_membership_clause(status).is_empty() {
        format!("{status_clause} AND {search}")
    } else {
        format!("{status_clause} AND t.queue_position >= 1 AND {search}")
    };
    assemble_threads_sql(
        status,
        order,
        cursor_sql,
        blocked,
        queue_membership_clause(status),
        queue_membership_clause(status),
        "",
        &active_where,
        &filtered_where,
        "p.display_position",
    )
}

/// Render the one statement every collection read executes.
///
/// The active Queue, the completed/excluded status pages and the stale cursor
/// page share the same bounded page, health, tag and cover projection. Callers
/// pass only the membership, predicate, totals and display-position fragments,
/// so a page can never disagree with a count computed by a sibling branch.
#[allow(clippy::too_many_arguments)]
fn assemble_threads_sql(
    status: &str,
    order: &str,
    cursor_sql: &str,
    blocked: &str,
    ranked_membership: &str,
    page_membership: &str,
    page_predicate: &str,
    active_count_where: &str,
    filtered_count_where: &str,
    queue_position_expr: &str,
) -> String {
    THREADS_SQL_PREFIX
        .replace("{status}", status)
        .replace(
            "{cover}",
            &crate::issue_cover::cover_sql("ei.metadata_json"),
        )
        .replace("{order}", order)
        .replace("{cursor}", cursor_sql)
        .replace("{blocked}", blocked)
        .replace("{ranked_membership}", ranked_membership)
        .replace("{page_membership}", page_membership)
        .replace("{page_predicate}", page_predicate)
        .replace("{queue_position_expr}", queue_position_expr)
        .replace("{active_count_where}", active_count_where)
        .replace("{filtered_count_where}", filtered_count_where)
        .replace("{activity_timestamp}", &iso_timestamp("p.last_activity_at"))
        .replace("{created_timestamp}", &iso_timestamp("p.created_at"))
        .replace("{tag_created_timestamp}", &iso_timestamp("tg.created_at"))
        .replace("{tag_updated_timestamp}", &iso_timestamp("tg.updated_at"))
}

fn queue_membership_clause(status: &str) -> &'static str {
    if status == "active" {
        "AND t.queue_position >= 1"
    } else {
        ""
    }
}
