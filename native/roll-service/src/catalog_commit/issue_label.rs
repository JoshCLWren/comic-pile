//! Shared issue-label normalization for series-mapping plans.
//!
//! One normalizer is shared between the Queue bootstrap plan and the commit
//! row resolver so a local label like `1/2` pairs with a provider `½` instead
//! of being dropped as an empty key. The canonical key comes from
//! `comicvine_matching::normalize_issue_label`, which already equates `1/2`
//! with `½` and keeps `1`, `1.MU`, `Annual 1` and `1/2` as four distinct
//! identities. An empty key means the label is genuinely unidentifiable and
//! never matches.

use crate::comicvine_matching::normalize_issue_label;

/// Canonical key for an issue label. Equal keys name the same identity; an
/// empty key means the label is genuinely unidentifiable and never matches.
///
/// `1/2` and `½` both canonicalize to `"1/2"`; `1`, `1.MU`, `Annual 1` and
/// `1/2` canonicalize to four distinct keys. A fraction is never converted to
/// an integer.
pub(crate) fn normalize_issue_number(value: &str) -> String {
    normalize_issue_label(value).canonical
}

/// Whether a label is a special/non-numeric issue that should be excluded from
/// exact matching (annuals, specials, omnibus, etc.). This targets genuinely
/// special labels rather than blanket-excluding every non-integer label.
pub(crate) fn is_special_issue(issue_number: &str) -> bool {
    let stripped = issue_number.trim().to_lowercase();
    if stripped.is_empty() {
        return true;
    }
    if stripped.chars().all(|c| matches!(c, 'i' | 'v' | 'x')) {
        return false;
    }
    let words = [
        "annual",
        "special",
        "hc",
        "tpb",
        "gn",
        "omnibus",
        "deluxe",
        "absolute",
        "hardcover",
        "trade paperback",
        "graphic novel",
    ];
    let tokens: Vec<&str> = stripped
        .split(|c: char| !c.is_alphabetic())
        .filter(|x| !x.is_empty())
        .collect();
    if words.iter().any(|w| {
        if w.contains(' ') {
            stripped.contains(w)
        } else {
            tokens.contains(w)
        }
    }) {
        return true;
    }
    if !stripped.bytes().any(|c| c.is_ascii_digit()) {
        return true;
    }
    stripped
        .rsplit_once('.')
        .is_some_and(|(_, tail)| !tail.is_empty() && !tail.bytes().any(|c| c.is_ascii_digit()))
}

/// Whether a label has no identifiable identity (empty canonical key).
pub(crate) fn is_ambiguous_issue(issue_number: &str) -> bool {
    normalize_issue_number(issue_number).is_empty()
}

/// Compare two issue labels for equality or equivalence, reusing the matching
/// module's comparison so the plan and the commit row resolver agree.
#[allow(unused_imports)]
use crate::comicvine_matching::compare_issue_labels;
#[allow(unused_imports)]
use crate::comicvine_matching::LabelMatch;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comicvine_matching::{compare_issue_labels, LabelMatch};

    #[test]
    fn fraction_equals_half_unicode_and_distinct_identities() {
        // #6342: 1/2 and ½ are the same non-integer identity.
        assert_eq!(compare_issue_labels("1/2", "½"), LabelMatch::Exact);
        // Both distinct from integers and from each other.
        assert_eq!(compare_issue_labels("1/2", "1"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1/2", "2"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1", "2"), LabelMatch::None);
        // Four distinct identities: 1, 1.MU, Annual 1, 1/2.
        assert_eq!(compare_issue_labels("1", "1.MU"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1", "Annual 1"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1", "1/2"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1.MU", "Annual 1"), LabelMatch::None);
        assert_eq!(compare_issue_labels("1.MU", "1/2"), LabelMatch::None);
        assert_eq!(compare_issue_labels("Annual 1", "1/2"), LabelMatch::None);
    }

    #[test]
    fn canonical_keys_are_distinct_and_never_empty_for_identifiable_labels() {
        assert_eq!(normalize_issue_number("1/2"), "1/2");
        assert_eq!(normalize_issue_number("½"), "1/2");
        assert_eq!(normalize_issue_number("1"), "1");
        assert_eq!(normalize_issue_number("1.MU"), "1.MU");
        assert_eq!(normalize_issue_number("Annual 1"), "annual 1");
        assert_ne!(normalize_issue_number("1"), normalize_issue_number("1.MU"));
        assert_ne!(
            normalize_issue_number("1"),
            normalize_issue_number("Annual 1")
        );
        assert_ne!(normalize_issue_number("1"), normalize_issue_number("1/2"));
        assert_ne!(
            normalize_issue_number("1.MU"),
            normalize_issue_number("Annual 1")
        );
        assert_ne!(
            normalize_issue_number("1.MU"),
            normalize_issue_number("1/2")
        );
        assert_ne!(
            normalize_issue_number("Annual 1"),
            normalize_issue_number("1/2")
        );
        // Genuinely unidentifiable labels produce an empty key that never matches.
        assert!(normalize_issue_number("").is_empty());
        assert!(is_ambiguous_issue(""));
    }

    #[test]
    fn special_labels_stay_excluded_but_fractions_do_not() {
        assert!(is_special_issue("Annual 1"));
        assert!(is_special_issue("1.MU"));
        // 1/2 is not special: it can match a provider half issue.
        assert!(!is_special_issue("1/2"));
        assert!(!is_ambiguous_issue("1/2"));
        assert!(!is_ambiguous_issue("1"));
    }
}
