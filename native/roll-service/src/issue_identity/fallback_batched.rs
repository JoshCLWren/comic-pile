use super::*;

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
    // Indexed by thread (#7109): only candidate threads' rows are visited,
    // never the reader's whole library per entry.
    let matching_thread_ids: std::collections::HashSet<i32> =
        matching_thread_ids.into_iter().collect();
    let mut matches: Vec<(i32, Option<String>, Option<String>, i32)> = matching_thread_ids
        .iter()
        .filter_map(|tid| fallback_index.by_thread.get(tid))
        .flatten()
        .map(|&idx| &fallback_index.rows[idx])
        .filter(|row| row.issue_norm == want_issue)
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

/// Pure (no SQL) title/number fallback using the preloaded guard indexes.
pub fn title_number_fallback_batched(
    series_name: &str,
    issue_number: &str,
    series_external_id: Option<&str>,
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
    let want_series = normalize_series_title_for_match(series_name);
    let want_issue = normalize_title_number(issue_number);
    if want_series.is_empty() || want_issue.is_empty() {
        return no_owned_issue_resolution();
    }
    // Indexed by (series, issue) (#7109): resolution visits only matching
    // owned rows, not the reader's whole library per entry.
    let mut matches: Vec<(i32, Option<String>, Option<String>, i32)> = fallback_index
        .matches_for(&want_series, &want_issue)
        .map(|row| {
            (
                row.id,
                row.status.clone(),
                row.read_at.clone(),
                row.thread_id,
            )
        })
        .collect();
    // An issue already confirmed against ComicVine would have been resolved by
    // the identity path; keeping it here would create a duplicate.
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
    if let Some(series_id) = series_external_id.map(str::trim).filter(|s| !s.is_empty()) {
        let mut verified = Vec::new();
        let mut unverifiable = Vec::new();
        for m in &matches {
            match identity_index.confirmed_series_by_thread.get(&m.3) {
                None => unverifiable.push(m.clone()),
                Some(ids) if ids.is_empty() => unverifiable.push(m.clone()),
                Some(ids) if ids.contains(series_id) => verified.push(m.clone()),
                // A thread confirmed to a different series is not a match.
                Some(_) => {}
            }
        }
        if !unverifiable.is_empty() {
            return (
                None,
                None,
                "ambiguous_title_number_unverifiable_series".to_string(),
                false,
                None,
                None,
            );
        }
        matches = verified;
        if matches.is_empty() {
            return no_owned_issue_resolution();
        }
    }
    if matches.len() == 1 {
        let m = &matches[0];
        return (
            Some(m.0),
            Some(m.0),
            "resolved_via_title_number_fallback".to_string(),
            false,
            m.1.clone(),
            m.2.clone(),
        );
    }
    (
        None,
        None,
        "ambiguous_title_number_multiple_matches".to_string(),
        false,
        None,
        None,
    )
}

/// Pure canonical resolution against the preloaded indexes. Mirrors the old
/// per-entry resolver exactly (including duplicate/read-status semantics) but
/// performs zero database round trips per entry.
pub(super) fn resolve_canonical_for_entry_batched(
    comicvine_issue_id: Option<&str>,
    series_name: &str,
    issue_number: &str,
    series_external_id: Option<&str>,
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
    let Some(cvid) = comicvine_issue_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return (
            None,
            None,
            "ambiguous_no_comicvine_id".to_string(),
            false,
            None,
            None,
        );
    };
    let Some(&eid) = identity_index.cvid_identity_ids.get(cvid) else {
        // Issue identity is unknown locally; try confirmed-series fallback when
        // the entry carries a ComicVine series id, then fall back to title/number.
        if let Some(series_id) = series_external_id.map(str::trim).filter(|s| !s.is_empty()) {
            let result = confirmed_series_fallback_batched(
                series_id,
                issue_number,
                fallback_index,
                identity_index,
            );
            if result.0.is_some() || result.2 == "ambiguous_confirmed_series_multiple_matches" {
                return result;
            }
        }
        return title_number_fallback_batched(
            series_name,
            issue_number,
            series_external_id,
            fallback_index,
            identity_index,
        );
    };
    let Some(issues) = identity_index
        .confirmed_owned_by_identity
        .get(&eid)
        .filter(|issues| !issues.is_empty())
    else {
        // Try confirmed-series fallback first when the entry carries a ComicVine
        // series id. This resolves entries whose series title differs from the
        // owned thread title but share the same confirmed series identity.
        if let Some(series_id) = series_external_id.map(str::trim).filter(|s| !s.is_empty()) {
            let result = confirmed_series_fallback_batched(
                series_id,
                issue_number,
                fallback_index,
                identity_index,
            );
            // If uniquely resolved or ambiguous, return it; otherwise fall through
            // to the title/number fallback.
            if result.0.is_some() || result.2 == "ambiguous_confirmed_series_multiple_matches" {
                return result;
            }
        }
        return title_number_fallback_batched(
            series_name,
            issue_number,
            series_external_id,
            fallback_index,
            identity_index,
        );
    };
    if issues.len() == 1 {
        let issue = &issues[0];
        return (
            Some(issue.id),
            Some(issue.id),
            "resolved_via_comicvine_canonical".to_string(),
            false,
            issue.status.clone(),
            issue.read_at.clone(),
        );
    }
    let mut read_rows: Vec<(i32, Option<String>, Option<String>)> = Vec::new();
    let mut all_unread = true;
    for issue in issues {
        if issue.status.as_deref() == Some("read") {
            all_unread = false;
            read_rows.push((issue.id, issue.status.clone(), issue.read_at.clone()));
        }
    }
    let canonical = if !all_unread {
        read_rows.sort_by(|a, b| {
            a.2.as_deref()
                .unwrap_or("9999")
                .cmp(b.2.as_deref().unwrap_or("9999"))
                .then(a.0.cmp(&b.0))
        });
        read_rows.first().map(|row| row.0).unwrap_or(issues[0].id)
    } else {
        issues
            .iter()
            .map(|issue| issue.id)
            .min()
            .unwrap_or(issues[0].id)
    };
    let canon_row = issues
        .iter()
        .find(|issue| issue.id == canonical)
        .unwrap_or(&issues[0]);
    let has_read = issues
        .iter()
        .any(|issue| issue.status.as_deref() == Some("read"));
    let has_unread = issues
        .iter()
        .any(|issue| issue.status.as_deref() != Some("read"));
    let status = if has_read && has_unread {
        "resolved_via_comicvine_canonical_ambiguous"
    } else {
        "resolved_via_comicvine_canonical"
    };
    (
        Some(canonical),
        Some(canonical),
        status.to_string(),
        true,
        canon_row.status.clone(),
        canon_row.read_at.clone(),
    )
}
