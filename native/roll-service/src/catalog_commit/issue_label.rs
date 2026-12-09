//! Commit-side wrapper over the shared issue-label matcher.
//!
//! The Queue bootstrap plan and the commit row resolver both need the same
//! issue-label identity rules the matcher uses for provider candidates, so
//! the rules live in the `comicvine_matching::labels` module and this module
//! adapts them to the commit planners' data flow. Keeping the wrapper here
//! keeps `catalog_commit.rs` from growing.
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

/// `true` when the label carries no identifiable issue identity.
pub(crate) fn issue_label_unidentifiable(label: &NormalizedIssueLabel) -> bool {
    label.canonical.is_empty()
}

/// Indices of `candidates` whose labels the shared matcher scores as the same
/// issue as `label`. An unidentifiable `label` matches nothing.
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
/// the same issue (counting the label itself). Unidentifiable labels score
/// zero so callers can distinguish "unique" from "unidentifiable".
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

#[cfg(test)]
mod tests {
    use super::*;

    fn label(value: &str) -> NormalizedIssueLabel {
        normalized_issue_label(value)
    }

    #[test]
    fn half_forms_are_one_identity() {
        let half = label("1/2");
        for other in ["½", "0.5", "2/4"] {
            assert!(
                issue_labels_match(&half, &label(other)),
                "1/2 must match {other}"
            );
        }
        assert_eq!(label("2/4").canonical, label("1/2").canonical);
    }

    #[test]
    fn distinct_issue_identities_stay_distinct() {
        let identities = ["1", "1.MU", "Annual 1", "1/2"].map(label);
        for (i, a) in identities.iter().enumerate() {
            for (j, b) in identities.iter().enumerate() {
                if i != j {
                    assert!(
                        !issue_labels_match(a, b),
                        "{:?} must not match {:?}",
                        a.canonical,
                        b.canonical
                    );
                }
            }
        }
        assert!(!issue_labels_match(&label("1/2"), &label("2")));
        assert!(!issue_labels_match(&label("½"), &label("1")));
        assert!(!issue_labels_match(&label("½"), &label("2")));
    }

    #[test]
    fn a_fraction_never_coerces_to_an_integer() {
        assert_ne!(label("1/2").canonical, label("1").canonical);
        assert_ne!(label("1/2").canonical, label("0").canonical);
        assert_ne!(label("3/2").canonical, label("1").canonical);
        assert!(!issue_labels_match(&label("1/2"), &label("1")));
    }

    #[test]
    fn empty_labels_never_match() {
        let empty_a = label("");
        let empty_b = label("   ");
        let half = label("1/2");
        assert!(issue_label_unidentifiable(&empty_a));
        assert!(issue_label_unidentifiable(&empty_b));
        assert!(!issue_labels_match(&empty_a, &empty_b));
        assert!(!issue_labels_match(&empty_a, &half));
        assert!(matching_label_indices(&empty_a, std::slice::from_ref(&half)).is_empty());
        assert_eq!(equivalent_label_counts(&[empty_a, half]), vec![0, 1]);
    }

    #[test]
    fn pairwise_match_covers_supported_equivalents() {
        let half = label("1/2");
        let candidates = vec![label("½"), label("0.5"), label("1")];
        assert_eq!(matching_label_indices(&half, &candidates), vec![0, 1]);
        assert_eq!(equivalent_label_counts(&candidates), vec![2, 2, 1]);
    }
}
