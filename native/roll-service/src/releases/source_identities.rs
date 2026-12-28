//! Read-only source identity window for release-recovery coverage (#7623).
//!
//! The public release list hides internal and retracted rows. Recovery needs
//! the identities of every recorded row in its bounded discovery window so a
//! hidden row never looks missing forever. This endpoint returns only the PR
//! number and merge SHA for rows in a bounded release-time window; no copy or
//! reader text leaves the ledger.

use super::*;
use chrono::{DateTime, Duration, SecondsFormat, Utc};

const MAX_WINDOW_HOURS: i64 = 720;
const MAX_IDENTITIES: i64 = 1000;

#[derive(Debug, Deserialize, Default)]
pub struct SourceIdentityQuery {
    pub repository: Option<String>,
    pub since: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecordedSourceIdentity {
    pub source_pr_number: i32,
    pub source_merge_sha: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecordedSourceIdentityResponse {
    pub identities: Vec<RecordedSourceIdentity>,
    pub since: String,
}

fn parse_since(raw: Option<&str>) -> Result<DateTime<Utc>, ApiError> {
    let value = raw.ok_or_else(|| unprocessable("since is required"))?;
    let parsed = DateTime::parse_from_rfc3339(value)
        .map_err(|_| unprocessable("since must be an ISO-8601 timestamp with a timezone"))?;
    let since = parsed.with_timezone(&Utc);
    let now = Utc::now();
    if since > now {
        return Err(unprocessable("since must not be in the future"));
    }
    if now - since > Duration::hours(MAX_WINDOW_HOURS) {
        return Err(unprocessable(format!(
            "since must be within {MAX_WINDOW_HOURS} hours"
        )));
    }
    Ok(since)
}

/// `GET /api/v2/releases/sourceIdentities` — recorded source identities in a
/// bounded release-time window, including hidden rows, with no release text.
#[utoipa::path(
    get,
    path = "/api/v2/releases/sourceIdentities",
    tag = "releases",
    operation_id = "releases_recorded_sources",
    description = "Source PR number and merge SHA for every recorded release row in a bounded window, including internal and retracted rows. No release text is returned. No reader credential is needed.",
    params(
        ("repository" = String, Query, description = "Source repository (owner/name)"),
        ("since" = String, Query, description = "Window start as ISO-8601 with timezone, within the last 720 hours")
    ),
    responses(
        (status = 200, description = "Recorded source identities in the window", body = RecordedSourceIdentityResponse),
        (status = 422, description = "Invalid repository or window", body = crate::ErrorBody<'static>),
        (status = 503, description = "Database temporarily unavailable")
    )
)]
pub async fn list_recorded_sources(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SourceIdentityQuery>,
) -> Result<Json<RecordedSourceIdentityResponse>, ApiError> {
    let repository = query.repository.as_deref().unwrap_or("").trim();
    if repository.is_empty() || repository.chars().count() > 255 {
        return Err(unprocessable(
            "repository must be between 1 and 255 characters",
        ));
    }
    let since = parse_since(query.since.as_deref())?;
    let since_text = since.to_rfc3339_opts(SecondsFormat::Secs, true);
    let conn = db::checkout(&state).await?;
    let rows = conn
        .query(
            "SELECT source_pr_number, source_merge_sha
             FROM releases
             WHERE source_repository = $1
               AND source_pr_number IS NOT NULL
               AND source_merge_sha IS NOT NULL
               AND released_at >= $2::text::timestamptz
               AND released_at <= NOW()
             ORDER BY released_at DESC, id DESC
             LIMIT $3",
            &[&repository, &since_text, &(MAX_IDENTITIES + 1)],
        )
        .await
        .map_err(db::query_error)?;
    if rows.len() as i64 > MAX_IDENTITIES {
        return Err(unprocessable(
            "release window has too many recorded sources; narrow the window",
        ));
    }
    let identities = rows
        .iter()
        .map(|row| RecordedSourceIdentity {
            source_pr_number: row.get(0),
            source_merge_sha: row.get(1),
        })
        .collect();
    Ok(Json(RecordedSourceIdentityResponse {
        identities,
        since: since_text,
    }))
}
