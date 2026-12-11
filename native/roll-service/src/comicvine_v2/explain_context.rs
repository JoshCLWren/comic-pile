//! Thread-context assembly for explainable matching (#6348).
//!
//! Split out of `explain.rs` to keep both modules within the file-size
//! budget. Builds the [`ThreadContext`] from rows the caller owns; never
//! cached across requests.

use std::collections::HashSet;

use serde_json::Value;

use crate::{db, ApiError, AppState};
use crate::auth::AuthenticatedUser;
use super::{not_found, python_str, unprocessable};

/// Local context the matcher uses to rank candidates. Assembled per request
/// from rows the caller owns; never cached across requests.
pub(super) struct ThreadContext {
    pub(super) thread_title: String,
    pub(super) issues: Vec<(i32, String)>,
    pub(super) origin_issue_number: Option<String>,
    pub(super) origin_issue_id: Option<i32>,
    pub(super) publisher: Option<String>,
    pub(super) start_year: Option<i32>,
    pub(super) aliases: Vec<String>,
    pub(super) volume_hint_ids: Vec<i32>,
    pub(super) source_volume_ids: Vec<i32>,
}

pub(super) fn normalized_name_key(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

pub(super) fn string_list(value: Option<&Value>) -> Vec<String> {
    let items: Vec<String> = match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        Some(Value::String(text)) => text
            .split(['\n', '\r', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    items.into_iter()
        .filter(|item| seen.insert(item.to_lowercase()))
        .take(20)
        .collect()
}

/// Publisher from a series-identity metadata document: either a bare string
/// or an object with a `name` key (both shapes occur in the wild).
fn series_doc_publisher(doc: &Value) -> Option<String> {
    match doc.get("publisher") {
        Some(Value::String(name)) => {
            let trimmed = name.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        }
        Some(Value::Object(_)) => doc
            .get("publisher")
            .and_then(|p| python_str(p.get("name")))
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn series_doc_start_year(doc: &Value) -> Option<i32> {
    match doc.get("start_year")? {
        Value::Number(n) => n.as_i64().and_then(|y| i32::try_from(y).ok()).filter(|y| (1000..=9999).contains(y)),
        Value::String(text) => {
            let trimmed = text.trim();
            (trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_digit()))
                .then(|| trimmed.parse::<i32>().ok())?
        }
        _ => None,
    }
}

/// Load the local thread context used to rank candidates.
///
/// Returns `Ok(None)` when neither a thread id nor an origin issue is given.
/// Database failures propagate as 500s; an origin issue that does not exist or
/// belongs to another reader is a 404, matching the issue-mapping endpoints.
pub(super) async fn load_thread_context(
    state: &AppState,
    user: &AuthenticatedUser,
    thread_id: Option<i32>,
    origin_issue_id: Option<i32>,
) -> Result<Option<ThreadContext>, ApiError> {
    if thread_id.is_none() && origin_issue_id.is_none() {
        return Ok(None);
    }
    let user_id = user.id();
    let connection = db::checkout(state).await?;

    let mut origin: Option<(i32, String)> = None;
    let mut origin_thread: Option<i32> = None;
    if let Some(origin_id) = origin_issue_id {
        let row = connection
            .query_opt(
                "SELECT i.thread_id, i.issue_number FROM issues i \
                 JOIN threads t ON t.id = i.thread_id \
                 WHERE i.id = $1 AND t.user_id = $2",
                &[&origin_id, &user_id],
            )
            .await
            .map_err(db::query_error)?;
        let Some(row) = row else {
            return Err(not_found(format!("Issue {origin_id} not found")));
        };
        let thread: i32 = row.get(0);
        if let Some(requested) = thread_id {
            if requested != thread {
                return Err(unprocessable(
                    "origin issue does not belong to the requested thread",
                ));
            }
        }
        origin = Some((origin_id, row.get(1)));
        origin_thread = Some(thread);
    }

    let effective_thread = thread_id
        .or(origin_thread)
        .expect("thread_id or origin issue must be present");

    let thread_row = connection
        .query_opt(
            "SELECT title FROM threads WHERE id = $1 AND user_id = $2",
            &[&effective_thread, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(thread_row) = thread_row else {
        return Err(not_found(format!("Thread {effective_thread} not found")));
    };
    let thread_title: String = thread_row.get(0);

    let issue_rows = connection
        .query(
            "SELECT id, issue_number FROM issues WHERE thread_id = $1 ORDER BY position, id",
            &[&effective_thread],
        )
        .await
        .map_err(db::query_error)?;
    let issues: Vec<(i32, String)> = issue_rows
        .iter()
        .map(|row| (row.get::<_, i32>(0), row.get::<_, String>(1)))
        .collect();

    // Confirmed series mapping documents: publisher, start year, the mapping's
    // own volume id, and any aliases the provider stored on the identity.
    let series_docs = connection
        .query(
            "SELECT ei.external_id, ei.metadata_json::text FROM thread_external_series_mappings m \
             JOIN external_identities ei ON ei.id = m.external_identity_id \
             WHERE m.thread_id = $1 AND m.status = 'confirmed' \
               AND ei.entity_type = 'series' AND ei.provider = 'comicvine' \
             ORDER BY m.confidence DESC NULLS LAST, ei.id",
            &[&effective_thread],
        )
        .await
        .map_err(db::query_error)?;
    let mut publisher = None;
    let mut start_year = None;
    let mut aliases: Vec<String> = Vec::new();
    let mut volume_hint_ids: Vec<i32> = Vec::new();
    for row in &series_docs {
        let external_id: String = row.get(0);
        if let Ok(id) = external_id.trim().parse::<i32>() {
            if id > 0 {
                volume_hint_ids.push(id);
            }
        }
        let doc: Value = match serde_json::from_str(&row.get::<_, String>(1)) {
            Ok(doc) => doc,
            Err(_) => continue,
        };
        if publisher.is_none() {
            publisher = series_doc_publisher(&doc);
        }
        if start_year.is_none() {
            start_year = series_doc_start_year(&doc);
        }
        for alias in string_list(doc.get("aliases")) {
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(&alias)) {
                aliases.push(alias);
            }
        }
    }

    // Confirmed sibling issues: their hydrated issue identities carry the
    // volume id under `metadata_json -> 'volume' ->> 'id'`.
    let sibling_rows = connection
        .query(
            "SELECT DISTINCT (ei.metadata_json::jsonb -> 'volume' ->> 'id') AS vid \
             FROM issues i \
             JOIN issue_external_identity_mappings m ON m.issue_id = i.id AND m.status = 'confirmed' \
             JOIN external_identities ei ON ei.id = m.external_identity_id \
                AND ei.provider = 'comicvine' AND ei.entity_type = 'issue' \
             WHERE i.thread_id = $1 AND i.id <> COALESCE($2, -1) \
               AND ei.metadata_json::jsonb -> 'volume' ->> 'id' ~ '^[0-9]{1,10}$'",
            &[&effective_thread, &origin_issue_id],
        )
        .await
        .map_err(db::query_error)?;
    for row in sibling_rows {
        let vid: String = row.get(0);
        if let Ok(id) = vid.parse::<i32>() {
            if id > 0 && !volume_hint_ids.contains(&id) {
                volume_hint_ids.push(id);
            }
        }
    }

    // CBL sources record how the same provider series is named across the
    // community's reading lists. Entries sharing a series identity are the
    // same volume, so their distinct names are real aliases, and their series
    // identities are candidate volume ids for this local series.
    let seed_names: Vec<String> = std::iter::once(thread_title.clone())
        .chain(aliases.iter().cloned())
        .map(|name| normalized_name_key(&name))
        .filter(|name| name.len() >= 3)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut source_volume_ids: Vec<i32> = Vec::new();
    if !seed_names.is_empty() {
        let alias_rows = connection
            .query(
                "SELECT DISTINCT btrim(other.series_name) \
                 FROM cbl_source_entries seed \
                 JOIN cbl_source_entries other \
                   ON other.external_series_identity_id = seed.external_series_identity_id \
                 WHERE seed.external_series_identity_id IS NOT NULL \
                   AND lower(btrim(seed.series_name)) = ANY($1) \
                 LIMIT 100",
                &[&seed_names],
            )
            .await
            .map_err(db::query_error)?;
        for row in alias_rows {
            let alias: String = row.get(0);
            let trimmed = alias.trim();
            if trimmed.is_empty() {
                continue;
            }
            if !aliases.iter().any(|a| a.eq_ignore_ascii_case(trimmed))
                && !trimmed.eq_ignore_ascii_case(thread_title.trim())
                && aliases.len() < 20
            {
                aliases.push(trimmed.to_owned());
            }
        }
        let vol_rows = connection
            .query(
                "SELECT DISTINCT ei.external_id \
                 FROM cbl_source_entries cse \
                 JOIN external_identities ei ON ei.id = cse.external_series_identity_id \
                 WHERE ei.provider = 'comicvine' AND ei.entity_type = 'series' \
                   AND lower(btrim(cse.series_name)) = ANY($1) \
                 LIMIT 100",
                &[&seed_names],
            )
            .await
            .map_err(db::query_error)?;
        for row in vol_rows {
            let external_id: String = row.get(0);
            if let Ok(id) = external_id.trim().parse::<i32>() {
                if id > 0 && !source_volume_ids.contains(&id) {
                    source_volume_ids.push(id);
                }
            }
        }
    }

    let origin_issue_id = origin.as_ref().map(|(id, _)| *id);
    let origin_issue_number = origin.map(|(_, number)| number);
    Ok(Some(ThreadContext {
        thread_title,
        issues,
        origin_issue_number,
        origin_issue_id,
        publisher,
        start_year,
        aliases,
        volume_hint_ids,
        source_volume_ids,
    }))
}

