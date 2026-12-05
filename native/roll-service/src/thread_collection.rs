//! Bounded page builders for the v2 threads collection.
//!
//! The route handler and query validation live in [`crate::threads`]; this
//! module owns the shared page assembly so the active, completed and excluded
//! collections keep one bounded cursor contract without growing the parent
//! module past its file-size ratchet.

use axum::Json;

use crate::{
    auth::VerifiedAccessClaims,
    threads::{
        attach_queue_exclusion_groups, decode_cursor, encode_cursor, normalize_search, query_page,
        validate_auth, PageRow, QueueCursor, ReadingProjection, ThreadListItem, ThreadListResponse,
    },
    ApiError, AppState,
};

pub(crate) fn make_next_page_token(
    sort: &str,
    search: &str,
    rows: &mut Vec<PageRow>,
    page_size: i64,
    projection: Option<&ReadingProjection>,
) -> Option<String> {
    if rows.len() <= page_size as usize {
        return None;
    }
    rows.truncate(page_size as usize);
    let last = rows.last()?;
    let values = match sort {
        "position" => vec![
            if projection.is_some_and(|p| !p.candidates.contains(&last.id)) {
                "1".into()
            } else {
                "0".into()
            },
            last.stored_position.to_string(),
            last.id.to_string(),
        ],
        "title" => vec![last.title.clone(), last.id.to_string()],
        _ => vec![
            last.created_at
                .strip_suffix('Z')
                .map(|v| format!("{v}+00:00"))
                .unwrap_or_else(|| last.created_at.clone()),
            last.id.to_string(),
        ],
    };
    Some(encode_cursor(&QueueCursor {
        sort: sort.to_string(),
        search: search.to_string(),
        values,
    }))
}

pub(crate) async fn list_active_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    sort: &str,
    page_size: i64,
    page_token: Option<&str>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let cursor = page_token
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, search))
        .transpose()?;

    // Grouping, availability and frontier require the evaluated graph before
    // the page can be ordered or sliced.
    let user = crate::auth::authenticate_claims(state, claims).await?;
    let validated = crate::option_inputs::load_option_inputs_contained(state, user).await?;
    let projection = ReadingProjection::build(&validated)?;
    let preauthenticated = Some(user.id());

    let (_auth, active_count, filtered_count, list_names, rows) = query_page(
        state,
        claims,
        preauthenticated,
        Some(&projection),
        search,
        sort,
        page_size,
        cursor.as_ref(),
        "active",
    )
    .await?;
    let reasons = projection.reasons(&list_names);

    let mut rows = rows;
    let next_page_token =
        make_next_page_token(sort, search, &mut rows, page_size, Some(&projection));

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

pub(crate) async fn list_simple_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    requested_sort: &str,
    page_size: i64,
    page_token: Option<&str>,
    status: &str,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let sort = if requested_sort == "position" {
        "created"
    } else {
        requested_sort
    };
    let cursor = page_token
        .filter(|token| !token.is_empty())
        .map(|token| decode_cursor(token, sort, search))
        .transpose()?;
    let (auth, _, _, _, mut rows) = query_page(
        state,
        claims,
        None,
        None,
        search,
        sort,
        page_size,
        cursor.as_ref(),
        status,
    )
    .await?;
    validate_auth(claims, &auth)?;
    let next_page_token = make_next_page_token(sort, search, &mut rows, page_size, None);
    let mut threads = rows
        .into_iter()
        .map(|mut row| {
            if status == "excluded" {
                row.queue_position = 0;
            }
            row.into_item(None, None)
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    if status == "excluded" {
        attach_queue_exclusion_groups(state, claims, &mut threads).await?;
    }
    Ok(Json(ThreadListResponse {
        threads,
        next_page_token,
        active_count: 0,
        filtered_count: None,
    }))
}

pub(crate) async fn list_completed_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    search: &str,
    requested_sort: &str,
    page_size: i64,
    page_token: Option<&str>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    list_simple_page(
        state,
        claims,
        search,
        requested_sort,
        page_size,
        page_token,
        "completed",
    )
    .await
}

/// Read one validated page of the authenticated reader's excluded threads.
///
/// Excluded uses authoritative queue exclusion semantics (`status='excluded'` rows
/// plus `queue_exclusion_group` provenance), not a plain active-queue filter:
/// excluded rows are not queue members and hold no live queue ordinal.
pub(crate) async fn list_excluded_page(
    state: &AppState,
    claims: &VerifiedAccessClaims,
    raw_search: Option<&str>,
    requested_sort: &str,
    page_size: i64,
    page_token: Option<&str>,
) -> Result<Json<ThreadListResponse>, ApiError> {
    let search = normalize_search(raw_search);
    list_simple_page(
        state,
        claims,
        &search,
        requested_sort,
        page_size,
        page_token,
        "excluded",
    )
    .await
}
