//! Series-title and Comic Vine series-identity matching for issue identity.
//!
//! Split out of [`crate::issue_identity`] to keep that module within its
//! file-size ratchet (#6336). Titles are compared after
//! `issue_identity::normalize_title_number`, so callers pass normalized text.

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
pub(crate) fn series_titles_match(left: &str, right: &str) -> bool {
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
pub(crate) fn normalize_series_external_id(value: &str) -> String {
    let trimmed = value.trim();
    let numeric = trimmed.rsplit('-').next().unwrap_or(trimmed);
    if !numeric.is_empty() && numeric.chars().all(|c| c.is_ascii_digit()) {
        numeric.to_owned()
    } else {
        trimmed.to_lowercase()
    }
}
