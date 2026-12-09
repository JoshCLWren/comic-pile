//! Reading List CBL candidates for the canonical v2 collection (#6500).

use super::{
    filter::{
        bad_page_token, decode_cursor, encode_cursor, parse_bounded_int, parse_nonnegative_int,
        DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE,
    },
    *,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
pub struct ListReadingListCblCandidatesQuery {
    /// Bounded candidates per page, 1-100 (default 50).
    pub page_size: Option<String>,
    /// Opaque continuation cursor from a previous page's `next_page_token`.
    pub page_token: Option<String>,
    /// Retained v1 alias for `page_size`; used only when `page_size` is absent.
    pub limit: Option<String>,
    /// Retained bounded offset for the first page (ignored with `page_token`).
    pub offset: Option<String>,
}

/// One bounded, owner-scoped page of ranked CBL candidates for a Reading
/// List. The input-entry fields are repeated on every page so a page is
/// self-describing; `candidates` is the ranked slice for this page.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListReadingListCblCandidatesResponse {
    pub list_id: i32,
    pub list_name: String,
    pub input_entry_count: i32,
    pub input_confirmed_total: i32,
    pub input_missing_count: i32,
    pub input_conflict_count: i32,
    pub input_ids: Vec<String>,
    pub entries: Vec<issue_identity::CblReadingListInputEntry>,
    /// Full ranked candidate total, not this page.
    pub candidates_total: i32,
    pub candidates: Vec<issue_identity::CblSourceComparisonMatch>,
    pub page_size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CandidatesPageCursor {
    /// Offset of the next page.
    o: i64,
    /// Page size the token was minted for; replay must match.
    s: i64,
    /// Owning Reading List id the token was minted for; replay must match.
    l: i32,
}

fn candidates_cursor(
    token: Option<&str>,
    list_id: i32,
    page_size: i64,
) -> Result<Option<CandidatesPageCursor>, ApiError> {
    let Some(token) = token.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let cursor: CandidatesPageCursor = decode_cursor(token)?;
    if cursor.l != list_id || cursor.s != page_size || cursor.o < 0 {
        return Err(bad_page_token());
    }
    Ok(Some(cursor))
}

/// `GET /api/v2/reading-lists/{list_id}/cblCandidates` — AIP-132 bounded,
/// paginated, owner-scoped collection. Reuses the shared v1 candidate
/// computation (set-based coverage queries, no per-candidate lookups); a
/// missing or other-account list returns 404.
pub async fn list_reading_list_cbl_candidates(
    user: AuthenticatedUser,
    State(state): State<Arc<AppState>>,
    Path(list_id): Path<i32>,
    Query(query): Query<ListReadingListCblCandidatesQuery>,
) -> Result<Json<ListReadingListCblCandidatesResponse>, issue_identity::IdentityError> {
    let page_size = if query.page_size.is_some() {
        parse_bounded_int(
            "page_size",
            query.page_size.as_deref(),
            DEFAULT_PAGE_SIZE,
            MAX_PAGE_SIZE,
        )?
    } else {
        parse_bounded_int(
            "limit",
            query.limit.as_deref(),
            DEFAULT_PAGE_SIZE,
            MAX_PAGE_SIZE,
        )?
    };
    let cursor = candidates_cursor(query.page_token.as_deref(), list_id, page_size)?;
    let offset = match cursor {
        Some(value) => value.o,
        None => parse_nonnegative_int("offset", query.offset.as_deref(), 0)?,
    };
    let fetch_limit = offset.checked_add(page_size).ok_or_else(bad_page_token)?;
    let full = issue_identity::find_cbl_candidates_for_reading_list_shared(
        state,
        user.id(),
        list_id,
        fetch_limit,
    )
    .await?;
    let total = i64::from(full.candidates_total);
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let candidates: Vec<issue_identity::CblSourceComparisonMatch> = full
        .candidates
        .into_iter()
        .skip(start)
        .take(page_size as usize)
        .collect();
    let next_page_token = (offset
        .checked_add(page_size)
        .is_some_and(|next| next < total))
    .then(|| {
        encode_cursor(&CandidatesPageCursor {
            o: offset + page_size,
            s: page_size,
            l: list_id,
        })
    });
    Ok(Json(ListReadingListCblCandidatesResponse {
        list_id: full.list_id,
        list_name: full.list_name,
        input_entry_count: full.input_entry_count,
        input_confirmed_total: full.input_confirmed_total,
        input_missing_count: full.input_missing_count,
        input_conflict_count: full.input_conflict_count,
        input_ids: full.input_ids,
        entries: full.entries,
        candidates_total: full.candidates_total,
        candidates,
        page_size,
        next_page_token,
    }))
}

/// Documentation-only reading-list candidates List operation.
#[utoipa::path(
    get,
    path = "/api/v2/reading-lists/{list_id}/cblCandidates",
    tag = "cbl-sources",
    params(
        ("list_id" = i32, Path, description = "Owned Reading List identifier"),
        ("page_size" = Option<String>, Query, description = "Bounded page size (1-100, default 50)"),
        ("page_token" = Option<String>, Query, description = "Opaque continuation cursor"),
        ("limit" = Option<String>, Query, description = "Retained v1 alias for page_size (1-100)"),
        ("offset" = Option<String>, Query, description = "Retained bounded first-page offset")
    ),
    responses(
        (status = 200, description = "One bounded page of ranked CBL candidates for the owned Reading List", body = ListReadingListCblCandidatesResponse),
        (status = 400, description = "Invalid page size or token"),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Reading List not found"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
#[allow(dead_code)]
pub fn list_reading_list_cbl_candidates_documentation() {}
