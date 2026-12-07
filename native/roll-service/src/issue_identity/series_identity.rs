//! Series-identity matching for CBL adoption (#6336).
//!
//! Comic Vine series identities arrive as bare ids (`26316`) or prefixed ids
//! (`4050-26316`), and thread titles carry a volume year the source may omit.
//! These helpers keep that normalization in one place so the preview, plan and
//! commit surfaces agree on which owned thread a source entry names.

use super::{
    normalize_title_number, AdoptionIdentityIndex, OwnedIssueFallbackIndex, OwnedIssueFallbackRow,
};

/// Split an already-normalized series title into its base name and a trailing
/// four-digit volume year (`nova (2007)` -> `("nova", Some("2007"))`).
fn split_trailing_year(value: &str) -> (&str, Option<&str>) {
    let trimmed = value.trim_end();
    if let Some(open) = trimmed.rfind('(') {
        if trimmed.ends_with(')') {
            let inner = &trimmed[open + 1..trimmed.len() - 1];
            if inner.len() == 4 && inner.chars().all(|c| c.is_ascii_digit()) {
                return (trimmed[..open].trim_end(), Some(inner));
            }
        }
    }
    (trimmed, None)
}

/// Compare normalized series titles, tolerating a volume year on only one
/// side. Two different explicit years stay distinct so `X-Men (1991)` never
/// matches `X-Men (2004)`.
pub(super) fn series_titles_match(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    let (left_base, left_year) = split_trailing_year(left);
    let (right_base, right_year) = split_trailing_year(right);
    if left_base != right_base {
        return false;
    }
    match (left_year, right_year) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

/// Comic Vine series identities appear both bare (`26316`) and prefixed
/// (`4050-26316`) depending on whether they came from an import or a CBL file.
pub(super) fn normalize_series_external_id(value: &str) -> String {
    let trimmed = value.trim();
    let numeric = trimmed.rsplit('-').next().unwrap_or(trimmed);
    if !numeric.is_empty() && numeric.chars().all(|c| c.is_ascii_digit()) {
        numeric.to_owned()
    } else {
        trimmed.to_lowercase()
    }
}

/// One entry's canonical resolution:
/// `(resolved_issue_id, canonical_issue_id, status, is_duplicate_identity,
/// read_status, read_at)`.
type EntryResolution = (
    Option<i32>,
    Option<i32>,
    String,
    bool,
    Option<String>,
    Option<String>,
);

/// Resolve an entry through its ComicVine series identity when the exact issue
/// identity is unknown: the reader already owns this issue number in a thread
/// confirmed to the same volume. Title spelling (year suffix, prefix) is
/// irrelevant here, unlike the title/number fallback.
pub(super) fn series_identity_fallback_batched(
    comicvine_issue_id: Option<&str>,
    series_external_id: Option<&str>,
    issue_number: &str,
    fallback_index: &OwnedIssueFallbackIndex,
    identity_index: &AdoptionIdentityIndex,
) -> Option<EntryResolution> {
    let series_id = series_external_id
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let series_key = normalize_series_external_id(series_id);
    let want_issue = normalize_title_number(issue_number);
    if want_issue.is_empty() {
        return None;
    }
    let thread_ids = identity_index
        .confirmed_threads_by_series
        .get(&series_key)?;
    let want_cvid = comicvine_issue_id.map(str::trim).filter(|s| !s.is_empty());
    let mut matches: Vec<&OwnedIssueFallbackRow> = fallback_index
        .rows
        .iter()
        .filter(|row| thread_ids.contains(&row.thread_id) && row.issue_norm == want_issue)
        // A different confirmed ComicVine issue at the same number is a
        // variant, not this entry; leave it source-only rather than claim it.
        .filter(|row| {
            identity_index
                .confirmed_cvids_by_issue
                .get(&row.id)
                .map(|ids| ids.is_empty() || want_cvid.is_some_and(|cvid| ids.contains(cvid)))
                .unwrap_or(true)
        })
        .collect();
    if matches.is_empty() {
        return None;
    }
    if matches.len() > 1 {
        // Leave ambiguity to the title/number fallback so its established
        // status names remain stable for the plan and commit surfaces.
        return None;
    }
    let row = matches.remove(0);
    Some((
        Some(row.id),
        Some(row.id),
        "resolved_via_comicvine_series_identity".to_string(),
        false,
        row.status.clone(),
        row.read_at.clone(),
    ))
}
