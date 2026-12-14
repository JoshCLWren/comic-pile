//! Reader-entered on-sale dates for canonical issues (#6656).
//!
//! An issue may carry one exact, date-only on-sale day that the reader typed
//! in. It is independent of ComicVine: nothing here looks a date up, infers one
//! from a mapping, or writes one on a schedule. Existing rows stay `NULL`
//! (unknown) and nothing fabricates a date for them.
//!
//! * `PATCH /api/v2/issues/{issue_id}/onSaleDate` sets, corrects or clears
//!   (`null`) the date of one owned canonical issue.
//! * `POST /api/v2/threads/{thread_id}/issues` accepts an optional
//!   `on_sale_date` only when the request creates exactly one issue, so a batch
//!   can never give every issue the same false date.
//! * `GET /api/v2/issues/{issue_id}` and the thread issue listing return
//!   `on_sale_date` (`YYYY-MM-DD` or `null`).
//!
//! A merged alias row is never a date authority: writes match only canonical
//! (`merged_into_issue_id IS NULL`) issues the caller owns, so an alias or a
//! foreign issue is a 404 and nothing changes. The write touches only the date
//! column; position, status, history, ratings, memberships and mappings are
//! left exactly as they were.
//!
//! Eligibility never reads this column alone (#6660): the snapshot loaders
//! resolve [`effective_on_sale_date`] — the reader date above, or else the
//! confirmed ComicVine exact-issue `store_date` — so a provider date gates
//! Roll only until the reader corrects or clears it, and clearing restores
//! the provider date without any backfill write.

use crate::{auth::AuthenticatedUser, db, ApiError, AppState};
use axum::{
    extract::{Path, State},
    Json,
};
use chrono::NaiveDate;
use serde::{Deserialize, Deserializer, Serialize};
use std::sync::Arc;
use tokio_postgres::Transaction;

/// Body of `PATCH /api/v2/issues/{issue_id}/onSaleDate`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct IssueOnSaleDateRequest {
    /// Exact on-sale day as `YYYY-MM-DD`, or `null` to clear it. The field is
    /// required so an omitted key can never clear a date by accident.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>, format = Date, example = "2026-12-16")]
    pub on_sale_date: Option<Option<String>>,
}

/// The issue's on-sale date after the write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct IssueOnSaleDateResponse {
    pub issue_id: i32,
    /// Exact on-sale day as `YYYY-MM-DD`; `null` when unknown.
    #[schema(value_type = Option<String>, format = Date)]
    pub on_sale_date: Option<String>,
}

/// Distinguish an explicit `null` (`Some(None)`) from a missing key (`None`).
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer).map(Some)
}

/// Parse one exact calendar day. Partial (`2026-12`), padded-free
/// (`2026-1-5`), timestamped and impossible (`2026-02-30`) values are refused.
pub fn parse(raw: &str) -> Result<NaiveDate, ApiError> {
    let invalid = || {
        ApiError::Unprocessable(format!(
            "on_sale_date must be an exact date as YYYY-MM-DD, got {raw:?}"
        ))
    };
    let shaped = raw.len() == 10
        && raw.char_indices().all(|(index, ch)| match index {
            4 | 7 => ch == '-',
            _ => ch.is_ascii_digit(),
        });
    if !shaped {
        return Err(invalid());
    }
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| invalid())
}

/// Validate an optional date offered while creating issues. A date may only
/// describe a single new issue; a range of several is ambiguous and refused.
pub fn for_new_issues(raw: Option<&str>, requested: usize) -> Result<Option<NaiveDate>, ApiError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let date = parse(raw)?;
    if requested != 1 {
        return Err(ApiError::Unprocessable(
            "on_sale_date can only be given when creating exactly one issue; \
             set each issue's date separately"
                .to_string(),
        ));
    }
    Ok(Some(date))
}

/// Resolve the effective on-sale day a reader's Roll eligibility sees (#6660).
///
/// An explicit reader-entered date (stored on the issue row) always wins over
/// a conflicting provider date, until it is cleared — clearing stores `None`
/// here, so the confirmed provider date applies again with no further write.
/// The provider candidate is ComicVine's exact-issue `store_date` from a
/// confirmed issue mapping only, parsed with the exact parser release-sync
/// intake already uses (`reading_plan_sync::parse_store_date`): a
/// `YYYY-MM-DD` day counts as that calendar day, and a full provider
/// timestamp counts as its UTC day. Missing, partial (`2026-12`, `2026-1-5`)
/// or impossible (`2026-02-30`) provider values are unknown and preserve
/// legacy eligibility — `cover_date` is never consulted because callers pass
/// only the confirmed `store_date` value.
pub fn effective_on_sale_date(reader: Option<&str>, provider: Option<&str>) -> Option<String> {
    if let Some(reader) = reader {
        return Some(reader.to_string());
    }
    provider
        .and_then(|raw| {
            crate::reading_plan_sync::parse_store_date(Some(&serde_json::Value::String(
                raw.to_string(),
            )))
        })
        .map(|stamp| stamp.date_naive().format("%Y-%m-%d").to_string())
}

/// Stamp the validated creation date on the issue(s) this request created.
pub async fn stamp_created(
    tx: &Transaction<'_>,
    created_ids: &[i32],
    date: Option<NaiveDate>,
) -> Result<(), ApiError> {
    let Some(date) = date else {
        return Ok(());
    };
    if created_ids.len() != 1 {
        return Err(ApiError::Unprocessable(
            "on_sale_date can only be given when creating exactly one issue".to_string(),
        ));
    }
    let day = date.format("%Y-%m-%d").to_string();
    tx.execute(
        "UPDATE issues SET on_sale_date = $2::text::date WHERE id = $1",
        &[&created_ids[0], &day],
    )
    .await
    .map_err(db::query_error)?;
    Ok(())
}

const WRITE_SQL: &str = "UPDATE issues i SET on_sale_date = $3::text::date \
     FROM threads t \
     WHERE i.id = $1 AND t.id = i.thread_id AND t.user_id = $2 \
       AND i.merged_into_issue_id IS NULL \
     RETURNING i.id, to_char(i.on_sale_date, 'YYYY-MM-DD')";

/// Set, correct or clear the on-sale date of one owned Issue.
///
/// `PATCH /api/v2/issues/{issue_id}/onSaleDate`.
#[utoipa::path(
    patch,
    path = "/api/v2/issues/{issue_id}/onSaleDate",
    tag = "issues",
    description = "Set, correct or clear (null) the reader-entered on-sale date of one owned canonical Issue. Date-only, independent of ComicVine; changes nothing else on the Issue.",
    params(("issue_id" = i32, Path, description = "Owned canonical Issue identifier")),
    request_body = IssueOnSaleDateRequest,
    responses(
        (status = 200, description = "Stored on-sale date", body = IssueOnSaleDateResponse),
        (status = 401, description = "Not authenticated"),
        (status = 404, description = "Issue not found, not owned, or a merged alias"),
        (status = 422, description = "Missing field or not an exact YYYY-MM-DD date"),
        (status = 503, description = "Database temporarily unavailable")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn patch_on_sale_date(
    State(state): State<Arc<AppState>>,
    user: AuthenticatedUser,
    Path(issue_id): Path<i32>,
    Json(request): Json<IssueOnSaleDateRequest>,
) -> Result<Json<IssueOnSaleDateResponse>, ApiError> {
    let wanted = request.on_sale_date.ok_or_else(|| {
        ApiError::Unprocessable("on_sale_date is required; send null to clear the date".to_string())
    })?;
    let day = match wanted.as_deref() {
        Some(raw) => Some(parse(raw)?.format("%Y-%m-%d").to_string()),
        None => None,
    };
    let connection = db::checkout(&state).await?;
    let row = connection
        .query_opt(WRITE_SQL, &[&issue_id, &user.id(), &day])
        .await
        .map_err(db::query_error)?
        .ok_or_else(|| ApiError::NotFound(format!("Issue {issue_id} not found")))?;
    Ok(Json(IssueOnSaleDateResponse {
        issue_id: row.get(0),
        on_sale_date: row.get(1),
    }))
}

/// The on-sale date route, registered from the handler that serves it.
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(patch_on_sale_date))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_exact_calendar_days() {
        assert_eq!(parse("2026-12-16").unwrap().to_string(), "2026-12-16");
        for raw in [
            "2026-12",
            "2026-1-05",
            "2026-02-30",
            "2026-12-16T00:00:00Z",
            " 2026-12-16",
            "16/12/2026",
            "",
        ] {
            assert!(parse(raw).is_err(), "{raw:?} must be refused");
        }
    }

    #[test]
    fn creation_dates_describe_exactly_one_issue() {
        assert_eq!(for_new_issues(None, 5).unwrap(), None);
        assert!(for_new_issues(Some("2026-12-16"), 1).unwrap().is_some());
        assert!(for_new_issues(Some("2026-12-16"), 3).is_err());
        assert!(for_new_issues(Some("bad"), 1).is_err());
    }

    #[test]
    fn reader_date_overrides_provider_until_cleared() {
        // A reader correction wins over a conflicting provider date in either
        // direction; clearing it (None) restores the provider date.
        assert_eq!(
            effective_on_sale_date(Some("2026-12-23"), Some("2026-12-16")).as_deref(),
            Some("2026-12-23")
        );
        assert_eq!(
            effective_on_sale_date(Some("2026-12-09"), Some("2026-12-16")).as_deref(),
            Some("2026-12-09")
        );
        assert_eq!(
            effective_on_sale_date(None, Some("2026-12-16")).as_deref(),
            Some("2026-12-16")
        );
        assert_eq!(effective_on_sale_date(None, None), None);
    }

    #[test]
    fn provider_date_must_be_a_valid_store_date_day() {
        for raw in [
            "2026-12",
            "2026-1-05",
            "2026-02-30",
            "2026-13-01",
            "1990",
            "garbage",
            "",
        ] {
            assert_eq!(
                effective_on_sale_date(None, Some(raw)),
                None,
                "{raw:?} must not become an on-sale date"
            );
        }
        assert_eq!(
            effective_on_sale_date(None, Some("2024-02-29")).as_deref(),
            Some("2024-02-29")
        );
        // A full provider timestamp is the same value release-sync intake
        // parses; its UTC day is the on-sale day.
        assert_eq!(
            effective_on_sale_date(None, Some("2026-12-16T00:00:00Z")).as_deref(),
            Some("2026-12-16")
        );
    }

    #[test]
    fn missing_key_differs_from_explicit_null() {
        let missing: IssueOnSaleDateRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(missing.on_sale_date, None);
        let cleared: IssueOnSaleDateRequest =
            serde_json::from_str(r#"{"on_sale_date":null}"#).unwrap();
        assert_eq!(cleared.on_sale_date, Some(None));
        let set: IssueOnSaleDateRequest =
            serde_json::from_str(r#"{"on_sale_date":"2026-12-23"}"#).unwrap();
        assert_eq!(set.on_sale_date, Some(Some("2026-12-23".into())));
    }
}
