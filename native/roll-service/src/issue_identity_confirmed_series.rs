//! Confirmed-series fallback for the batched CBL adoption preview resolver.
//!
//! Moved out of `issue_identity` to keep that module under its file-size ratchet
//! cap. The implementation is unchanged; `issue_identity` re-exports the public
//! entry point so callers and tests keep importing it from there.

use crate::issue_identity::{
    no_owned_issue_resolution, normalize_title_number, AdoptionIdentityIndex,
    OwnedIssueFallbackIndex,
};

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
