//! Owner-scoped conflict detection for single-issue ComicVine imports.
//!
//! An exact issue mapping is only one way an import can duplicate a reader's
//! library. CBL source rows also carry a volume identity and a series title;
//! both must find an existing series before the import creates another thread.
//!
//! A volume confirmed on exactly one owned thread joins that thread when the
//! requested issue number is free (#6417). An occupied number, or a title that
//! already names an owned series without a confirmed volume, is a structured
//! 409 that names the thread and issue so the reader can open it instead of
//! creating a silent duplicate (#6491).

use crate::{
    catalog_commit::volume_identity::equivalent_title,
    comicvine_matching::{compare_issue_labels, normalize_title, LabelMatch},
    db, ApiError,
};
use axum::http::StatusCode;
use serde_json::json;
use tokio_postgres::Transaction;

/// What a single-issue import must do after checking the reader's library.
pub(crate) enum ImportDecision {
    /// No owned series matches: create a thread and record the volume mapping.
    NewThread,
    /// Exactly one owned thread is confirmed to the volume and the requested
    /// issue number is free: insert the issue into that thread.
    JoinThread(i32),
    /// The import would duplicate an owned series or occupied issue number.
    Conflict(ApiError),
}

struct ExistingSeries {
    id: i32,
    title: String,
}

struct ExistingIssue {
    id: i32,
    number: String,
}

fn conflict(
    code: &'static str,
    comicvine_issue_id: i32,
    comicvine_volume_id: Option<i32>,
    requested_issue_number: &str,
    series: &ExistingSeries,
    issue: Option<ExistingIssue>,
) -> ApiError {
    let message = match code {
        "duplicate_physical_issue" => format!(
            "ComicVine issue {comicvine_issue_id} already exists as issue {}",
            issue.as_ref().map_or(0, |existing| existing.id)
        ),
        "duplicate_issue_number" => format!(
            "Issue number {} already exists in {}",
            issue
                .as_ref()
                .map_or(requested_issue_number, |existing| existing.number.as_str()),
            series.title
        ),
        _ => format!("Series {} already exists in your ComicPile", series.title),
    };
    // Preserve the frozen legacy response for callers that only supplied an
    // issue id. CBL callers provide a volume id and receive the owned-series
    // context needed to name and open the conflicting thread.
    let include_series_context =
        comicvine_volume_id.is_some() || code != "duplicate_physical_issue";
    let mut detail = json!({
        "code": code,
        "comicvine_issue_id": comicvine_issue_id,
        "existing_issue_id": issue.as_ref().map(|existing| existing.id),
        "message": message,
    });
    if include_series_context {
        detail["existing_thread_id"] = json!(series.id);
        detail["existing_thread_title"] = json!(series.title);
        detail["existing_issue_number"] =
            json!(issue.as_ref().map(|existing| existing.number.as_str()));
    }
    ApiError::StructuredDetail {
        status: StatusCode::CONFLICT,
        message: message.clone(),
        detail,
    }
}

/// #6417 join contract plus the #6491 open-existing identity, in one body.
fn issue_number_conflict(
    series: &ExistingSeries,
    issue: &ExistingIssue,
    requested_issue_number: &str,
) -> ApiError {
    let message = format!(
        "Issue number {} already exists in {}",
        issue.number, series.title
    );
    ApiError::structured(
        StatusCode::CONFLICT,
        json!({
            "code": "issue_number_conflict",
            "thread_id": series.id,
            "thread_title": series.title,
            "issue_number": requested_issue_number,
            "existing_issue_id": issue.id,
            // CBL Add dialog: name and open the owned thread/issue (#6491).
            "existing_thread_id": series.id,
            "existing_thread_title": series.title,
            "existing_issue_number": issue.number,
            "message": message,
        }),
    )
}

/// Significant literal terms used only to bound the title-candidate query.
/// Exact title equivalence is decided in Rust by [`equivalent_title`].
fn title_search_terms(title: &str) -> Vec<String> {
    let normalized = normalize_title(title);
    let mut tokens = Vec::new();
    for token in normalized.split_whitespace() {
        if !tokens.iter().any(|existing| existing == token) {
            tokens.push(token.to_string());
        }
    }
    let mut significant: Vec<String> = tokens
        .iter()
        .filter(|token| token.chars().count() >= 3)
        .cloned()
        .collect();
    if significant.is_empty() {
        return tokens.into_iter().take(6).collect();
    }
    significant.sort_by_key(|token| std::cmp::Reverse(token.chars().count()));
    significant.into_iter().take(6).collect()
}

/// One set-based read of every issue in the candidate threads.
async fn issues_by_thread(
    tx: &Transaction<'_>,
    thread_ids: &[i32],
) -> Result<Vec<(i32, ExistingIssue)>, ApiError> {
    let rows = tx
        .query(
            "SELECT id, thread_id, issue_number FROM issues \
             WHERE thread_id = ANY($1::int[]) ORDER BY thread_id, position, id",
            &[&thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    Ok(rows
        .iter()
        .map(|row| {
            (
                row.get::<_, i32>(1),
                ExistingIssue {
                    id: row.get(0),
                    number: row.get(2),
                },
            )
        })
        .collect())
}

fn occupied_issue(
    issues: &[(i32, ExistingIssue)],
    thread_id: i32,
    requested_issue_number: &str,
) -> Option<ExistingIssue> {
    issues
        .iter()
        .find(|(candidate, issue)| {
            *candidate == thread_id
                && compare_issue_labels(&issue.number, requested_issue_number) != LabelMatch::None
        })
        .map(|(_, issue)| ExistingIssue {
            id: issue.id,
            number: issue.number.clone(),
        })
}

/// Decide whether the import joins an owned thread, creates one, or conflicts.
///
/// The caller holds the reader's queue advisory lock, so concurrent imports
/// make the same decision serially against committed state.
pub(crate) async fn resolve_import(
    tx: &Transaction<'_>,
    user_id: i32,
    comicvine_issue_id: i32,
    title: &str,
    comicvine_volume_id: Option<i32>,
    requested_issue_number: &str,
) -> Result<ImportDecision, ApiError> {
    let external_id = comicvine_issue_id.to_string();
    if let Some(row) = tx
        .query_opt(
            "SELECT i.id, i.issue_number, t.id, t.title FROM external_identities e \
             JOIN issue_external_identity_mappings m ON m.external_identity_id = e.id \
             JOIN issues i ON i.id = m.issue_id \
             JOIN threads t ON t.id = i.thread_id \
             WHERE e.provider = 'comicvine' AND e.entity_type = 'issue' \
               AND e.external_id = $1 AND m.status = 'confirmed' AND t.user_id = $2 \
             ORDER BY (i.status = 'read') DESC, i.read_at ASC NULLS LAST, i.id \
             LIMIT 1",
            &[&external_id, &user_id],
        )
        .await
        .map_err(db::query_error)?
    {
        let series = ExistingSeries {
            id: row.get(2),
            title: row.get(3),
        };
        let issue = ExistingIssue {
            id: row.get(0),
            number: row.get(1),
        };
        return Ok(ImportDecision::Conflict(conflict(
            "duplicate_physical_issue",
            comicvine_issue_id,
            comicvine_volume_id,
            requested_issue_number,
            &series,
            Some(issue),
        )));
    }

    let mut volume_candidates = Vec::new();
    if let Some(volume_id) = comicvine_volume_id {
        let rows = tx
            .query(
                "SELECT DISTINCT t.id, t.title FROM thread_external_series_mappings m \
                 JOIN threads t ON t.id = m.thread_id \
                 JOIN external_identities e ON e.id = m.external_identity_id \
                 WHERE t.user_id = $1 AND m.status = 'confirmed' \
                   AND e.entity_type = 'series' AND e.provider = 'comicvine' \
                   AND e.external_id = $2 ORDER BY t.id",
                &[&user_id, &volume_id.to_string()],
            )
            .await
            .map_err(db::query_error)?;
        volume_candidates.extend(rows.iter().map(|row| ExistingSeries {
            id: row.get(0),
            title: row.get(1),
        }));
    }

    // A confirmed volume on exactly one owned thread is the successful join
    // path (#6417). Only an occupied number stops it.
    if volume_candidates.len() == 1 {
        let series = volume_candidates.remove(0);
        let issues = issues_by_thread(tx, &[series.id]).await?;
        if let Some(issue) = occupied_issue(&issues, series.id, requested_issue_number) {
            return Ok(ImportDecision::Conflict(issue_number_conflict(
                &series,
                &issue,
                requested_issue_number,
            )));
        }
        return Ok(ImportDecision::JoinThread(series.id));
    }

    // No unique volume mapping: a title-equivalent owned series is still a
    // duplicate. Several volume mappings stay a new-thread import rather than
    // guessing between sibling threads (#6417); only an explicit title match
    // overrides that.
    let terms = title_search_terms(title);
    if terms.is_empty() {
        return Ok(ImportDecision::NewThread);
    }
    let volume_thread_ids: Vec<i32> = volume_candidates.iter().map(|series| series.id).collect();
    let rows = tx
        .query(
            "SELECT t.id, t.title FROM threads t \
             WHERE t.user_id = $1 AND NOT (t.id = ANY($3::int[])) \
               AND EXISTS (SELECT 1 FROM unnest($2::text[]) AS term \
                           WHERE strpos(lower(t.title), term) > 0) \
             ORDER BY t.id",
            &[&user_id, &terms, &volume_thread_ids],
        )
        .await
        .map_err(db::query_error)?;
    let candidates: Vec<ExistingSeries> = rows
        .iter()
        .filter(|row| equivalent_title(row.get::<_, String>(1).as_str(), title))
        .map(|row| ExistingSeries {
            id: row.get(0),
            title: row.get(1),
        })
        .collect();
    if candidates.is_empty() {
        return Ok(ImportDecision::NewThread);
    }

    let candidate_ids: Vec<i32> = candidates.iter().map(|series| series.id).collect();
    let issues = issues_by_thread(tx, &candidate_ids).await?;
    for series in &candidates {
        if let Some(issue) = occupied_issue(&issues, series.id, requested_issue_number) {
            return Ok(ImportDecision::Conflict(conflict(
                "duplicate_issue_number",
                comicvine_issue_id,
                comicvine_volume_id,
                requested_issue_number,
                series,
                Some(issue),
            )));
        }
    }

    Ok(ImportDecision::Conflict(conflict(
        "duplicate_series",
        comicvine_issue_id,
        comicvine_volume_id,
        requested_issue_number,
        &candidates[0],
        None,
    )))
}

#[cfg(test)]
mod tests {
    use super::title_search_terms;

    #[test]
    fn title_terms_keep_significant_unique_tokens() {
        assert_eq!(
            title_search_terms("CBL: Gambit (1999)"),
            vec!["gambit", "1999", "cbl"]
        );
        assert_eq!(title_search_terms("X-Men"), vec!["men"]);
        assert_eq!(title_search_terms("###"), Vec::<String>::new());
    }
}
