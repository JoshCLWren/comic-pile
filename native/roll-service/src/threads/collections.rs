//! Filtered collection pages for `GET /api/v2/threads` (#5971).
//!
//! The active, completed and excluded collections share one bounded page
//! contract: validated `search` / `sort` (with the documented `order_by`
//! alias), a `page_size` inside the 1-200 bound, and an opaque keyset cursor
//! that is bound to the sort and search that issued it. Excluded rows are read
//! through the authoritative queue exclusion semantics rather than a plain
//! active-queue filter; the stale collection lives in `thread_lifecycle`
//! because it reads the canonical eligibility projection directly.

use super::*;

/// Resolve the documented `order_by` alias against the legacy `sort` name.
///
/// Both names address the same ordering, so supplying two different values is
/// a contradiction instead of a silent precedence rule.
pub(super) fn resolve_sort(sort: Option<&str>, order_by: Option<&str>) -> Result<String, ApiError> {
    let chosen = match (sort, order_by) {
        (Some(s), Some(o)) if s != o => {
            return Err(bad_request(
                "sort and order_by must match when both are provided",
            ));
        }
        (Some(s), _) => s,
        (None, Some(o)) => o,
        (None, None) => "position",
    };
    if !matches!(chosen, "position" | "title" | "created") {
        return Err(bad_request("sort must be one of: position, title, created"));
    }
    Ok(chosen.to_string())
}

/// Validate the filtered-read collection selector, defaulting to `active`.
pub(super) fn normalize_collection(collection: Option<&str>) -> Result<&str, ApiError> {
    match collection.unwrap_or("active") {
        "active" | "completed" | "excluded" | "stale" => Ok(collection.unwrap_or("active")),
        _ => Err(bad_request(
            "collection must be one of: active, completed, excluded, stale",
        )),
    }
}

/// Truncate an over-fetched page and encode its keyset continuation token.
fn make_next_page_token(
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

/// Read one page of the authenticated reader's active threads.
pub(super) async fn list_active_page(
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
    let validated = option_inputs::load_option_inputs_contained(state, user).await?;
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

/// Read one bounded page of a non-queue collection (`completed`, `excluded`).
async fn list_simple_page(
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

/// Read one page of the authenticated reader's completed threads.
pub(super) async fn list_completed_page(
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
