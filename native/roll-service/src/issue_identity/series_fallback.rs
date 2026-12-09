//! Confirmed ComicVine series-identity fallback for the batched CBL adoption
//! preview resolver (#6419).
//!
//! When an entry carries a ComicVine series id and its exact issue identity is
//! unknown or unconfirmed, [`confirmed_series_fallback_batched`] looks for owned
//! issues with the entry's issue number inside threads whose confirmed series
//! mapping matches that series id. It is pure (no SQL): the bounded candidate
//! loading that feeds it lives beside the preview loader in
//! [`issue_identity`](crate::issue_identity).

use super::{
    no_owned_issue_resolution, normalize_title_number, tx_db_error, AdoptionIdentityIndex,
    DbExec, OwnedIssueFallbackIndex,
};
use crate::ApiError;

/// Pure (no SQL) confirmed-series fallback: when the entry carries a ComicVine
/// series id and the exact issue identity is unknown or unconfirmed, look for
/// owned issues with the entry's issue number inside threads whose confirmed
/// series mapping matches that series id. Resolve only a unique match, keep the
/// existing confirmed-issue guard so a thread holding a different confirmed
/// ComicVine issue at the same number is not claimed, and report multiple
/// matches as ambiguous.
pub fn confirmed_series_fallback_batched(
    series_external_id: &str,
    issue_number: &str,
    fallback_index: &OwnedIssueFallbackIndex,
    identity_index: &AdoptionIdentityIndex,
) -> (
    Option<i32>,
    Option<i32>,
    String,
    bool,
    Option<String>,
    Option<String>,
) {
    let want_issue = normalize_title_number(issue_number);
    if want_issue.is_empty() {
        return no_owned_issue_resolution();
    }

    // Find all thread_ids confirmed to this ComicVine series.
    let matching_thread_ids: Vec<i32> = identity_index
        .confirmed_series_by_thread
        .iter()
        .filter_map(|(tid, series_ids)| {
            if series_ids.contains(series_external_id) {
                Some(*tid)
            } else {
                None
            }
        })
        .collect();

    if matching_thread_ids.is_empty() {
        return no_owned_issue_resolution();
    }

    // Collect owned issues in those threads with the matching issue number.
    let mut matches: Vec<(i32, Option<String>, Option<String>, i32)> = fallback_index
        .rows
        .iter()
        .filter(|row| matching_thread_ids.contains(&row.thread_id) && row.issue_norm == want_issue)
        .map(|row| {
            (
                row.id,
                row.status.clone(),
                row.read_at.clone(),
                row.thread_id,
            )
        })
        .collect();

    // An issue already confirmed against a DIFFERENT ComicVine issue must not be
    // claimed by this series fallback. The confirmed-issue guard in
    // `title_number_fallback_batched` only filters issues with ANY confirmed
    // ComicVine identity; here we must be stricter: exclude issues confirmed to
    // a different issue id at the same number.
    matches.retain(|m| {
        identity_index
            .confirmed_cvids_by_issue
            .get(&m.0)
            .map(|ids| ids.is_empty())
            .unwrap_or(true)
    });

    if matches.is_empty() {
        return no_owned_issue_resolution();
    }

    if matches.len() == 1 {
        let m = &matches[0];
        return (
            Some(m.0),
            Some(m.0),
            "resolved_via_confirmed_series_fallback".to_string(),
            false,
            m.1.clone(),
            m.2.clone(),
        );
    }

    (
        None,
        None,
        "ambiguous_confirmed_series_multiple_matches".to_string(),
        false,
        None,
        None,
    )
}

/// Attempt the confirmed-series fallback when the entry carries a ComicVine
/// series id. Returns `Some(result)` only for a unique match or an ambiguous
/// multi-match, so callers keep their exact-identity and title/number lanes
/// when the series lane has nothing to say.
pub(crate) fn confirmed_series_attempt(
    series_external_id: Option<&str>,
    issue_number: &str,
    fallback_index: &OwnedIssueFallbackIndex,
    identity_index: &AdoptionIdentityIndex,
) -> Option<(Option<i32>, Option<i32>, String, bool, Option<String>, Option<String>)> {
    let series_id = series_external_id
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let result = confirmed_series_fallback_batched(
        series_id,
        issue_number,
        fallback_index,
        identity_index,
    );
    let resolved = result.0.is_some();
    let ambiguous = result.2.starts_with("ambiguous_confirmed_series");
    (resolved || ambiguous).then_some(result)
}

/// One bounded statement for the whole list: every thread confirmed to any
/// ComicVine series id carried by an entry. The series fallback matches on this
/// identity even when the thread title differs from the CBL series name, so the
/// preview must load these threads independently of the title/number candidates.
pub(crate) async fn load_confirmed_series_threads<E: DbExec>(
    tx: &E,
    series_external_ids: &[String],
) -> Result<Vec<i32>, ApiError> {
    if series_external_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = tx
        .run_query(
            r#"
        SELECT DISTINCT tesm.thread_id
        FROM thread_external_series_mappings tesm
        JOIN external_identities ei ON ei.id = tesm.external_identity_id
        WHERE tesm.status = 'confirmed'
          AND ei.provider = 'comicvine' AND ei.entity_type = 'series'
          AND ei.external_id = ANY($1)
        "#,
            &[&series_external_ids],
        )
        .await
        .map_err(|e| tx_db_error(e, "confirmed series threads"))?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

/// Extend the batched candidate id lists with every owned issue the series
/// fallback could claim: an issue whose number appears in the entry list and
/// whose thread is confirmed to one of the entry series. Pure, so the preview
/// keeps a fixed statement count and the candidate logic stays unit-testable.
pub fn extend_series_fallback_candidates(
    fallback_index: &OwnedIssueFallbackIndex,
    series_mapped_threads: &[i32],
    entry_issue_numbers: &[String],
    candidate_issue_ids: &mut Vec<i32>,
    candidate_thread_ids: &mut Vec<i32>,
) {
    if series_mapped_threads.is_empty() || entry_issue_numbers.is_empty() {
        return;
    }
    let threads: std::collections::HashSet<i32> =
        series_mapped_threads.iter().copied().collect();
    let numbers: std::collections::HashSet<&str> = entry_issue_numbers
        .iter()
        .map(String::as_str)
        .collect();
    for owned in &fallback_index.rows {
        if threads.contains(&owned.thread_id) && numbers.contains(owned.issue_norm.as_str()) {
            candidate_issue_ids.push(owned.id);
            candidate_thread_ids.push(owned.thread_id);
        }
    }
}
