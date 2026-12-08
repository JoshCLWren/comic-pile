//! Commit-side wrapper over the shared issue-label matcher.
//!
//! The Queue bootstrap plan and the commit row resolver both need the same
//! issue-label identity rules the matcher uses for provider candidates, so
//! the rules live in `comicvine_matching` and this module adapts them to the
//! commit planners' data flow. Keeping the wrapper here keeps
//! `catalog_commit.rs` from growing.
//!
//! Identity rules inherited from the shared normalizer:
//!
//! - `1/2`, `½` and `0.5` are the same non-integer issue; `1`, `1.MU`,
//!   `Annual 1` and `1/2` are four distinct identities.
//! - A label with no identifiable content (empty key) never matches anything,
//!   including another empty label.
//! - A fraction is never coerced to an integer.

use crate::comicvine_matching::{
    compare_normalized_issue_labels, normalize_issue_label, LabelMatch, NormalizedIssueLabel,
};

/// The shared label identity for a raw issue label.
///
/// Returns the shared normalizer's canonical key, collapsing every equivalent
/// spelling of the same issue (`1/2`, `½`, …) onto one key. The empty string
/// means the label carries no identifiable content and must never match.
pub(crate) fn issue_label_key(value: &str) -> String {
    normalize_issue_label(value).canonical
}

/// Normalized label for pairwise identity checks.
pub(crate) fn normalized_issue_label(value: &str) -> NormalizedIssueLabel {
    normalize_issue_label(value)
}

/// True when the shared matcher scores the two labels as the same issue
/// (exact, or a supported equivalent such as `1/2` vs `0.5`). Empty labels
/// never match.
pub(crate) fn issue_labels_match(
    local: &NormalizedIssueLabel,
    candidate: &NormalizedIssueLabel,
) -> bool {
    if local.canonical.is_empty() || candidate.canonical.is_empty() {
        return false;
    }
    !matches!(
        compare_normalized_issue_labels(local, candidate),
        LabelMatch::None
    )
}

/// Indices of `candidates` whose labels the shared matcher scores as the same
/// issue as `label`. An empty `label` matches nothing.
pub(crate) fn matching_label_indices(
    label: &NormalizedIssueLabel,
    candidates: &[NormalizedIssueLabel],
) -> Vec<usize> {
    if label.canonical.is_empty() {
        return Vec::new();
    }
    candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| issue_labels_match(label, candidate))
        .map(|(index, _)| index)
        .collect()
}

/// For each label, how many labels in `labels` the shared matcher scores as
/// the same issue (counting the label itself). Empty labels score zero.
pub(crate) fn equivalent_label_counts(labels: &[NormalizedIssueLabel]) -> Vec<usize> {
    let mut counts = vec![0; labels.len()];
    for (i, count) in counts.iter_mut().enumerate() {
        if labels[i].canonical.is_empty() {
            continue;
        }
        *count = labels
            .iter()
            .filter(|candidate| issue_labels_match(&labels[i], candidate))
            .count();
    }
    counts
}

/// `true` when the label carries no identifiable issue identity.
pub(crate) fn issue_label_unidentifiable(label: &NormalizedIssueLabel) -> bool {
    label.canonical.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(value: &str) -> String {
        issue_label_key(value)
    }

    #[test]
    fn half_forms_share_one_identity() {
        assert_eq!(key("1/2"), key("½"));
        assert_eq!(key("1/2"), key("0.5"));
        assert_eq!(key("2/4"), key("1/2"));
    }

    #[test]
    fn distinct_issue_identities_stay_distinct() {
        let keys = [key("1"), key("1.MU"), key("Annual 1"), key("1/2")];
        let mut unique = keys.to_vec();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 4, "1, 1.MU, Annual 1 and 1/2 must not collide");
        assert_ne!(key("1/2"), key("1"));
        assert_ne!(key("1/2"), key("2"));
        assert_ne!(key("½"), key("1"));
        assert_ne!(key("½"), key("2"));
    }

    #[test]
    fn a_fraction_never_coerces_to_an_integer() {
        assert_ne!(key("1/2"), key("1"));
        assert_ne!(key("1/2"), key("0"));
        assert_ne!(key("3/2"), key("1"));
    }

    #[test]
    fn empty_labels_never_match() {
        let empty_a = normalized_issue_label("");
        let empty_b = normalized_issue_label("   ");
        let half = normalized_issue_label("1/2");
        assert_eq!(key(""), "");
        assert!(!issue_labels_match(&empty_a, &empty_b));
        assert!(!issue_labels_match(&empty_a, &half));
        assert!(matching_label_indices(&empty_a, &[half.clone()]).is_empty());
        assert_eq!(equivalent_label_counts(&[empty_a, half]), vec![0, 1]);
    }

    #[test]
    fn pairwise_match_covers_supported_equivalents() {
        let half = normalized_issue_label("1/2");
        let unicode_half = normalized_issue_label("½");
        let decimal_half = normalized_issue_label("0.5");
        let one = normalized_issue_label("1");
        assert!(issue_labels_match(&half, &unicode_half));
        assert!(issue_labels_match(&half, &decimal_half));
        assert!(!issue_labels_match(&half, &one));
        let candidates = vec![unicode_half, decimal_half, one];
        assert_eq!(matching_label_indices(&half, &candidates), vec![0, 1]);
        assert_eq!(equivalent_label_counts(&candidates), vec![2, 2, 1]);
    }
}
