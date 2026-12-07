//! Shared issue-label normalizer for series-mapping plans.
//!
//! Wraps `crate::comicvine_matching` so the Queue bootstrap plan and the
//! commit row resolver share one canonical label comparison instead of the
//! commit file's integer-only `normalize_issue_number`. Extracted from
//! `catalog_commit.rs` so the oversized commit file does not grow.

use crate::comicvine_matching::{
    compare_issue_labels, normalize_issue_label as cm_normalize_issue_label, LabelMatch,
};

/// Canonical comparison key for an issue label. Empty means the label is
/// genuinely unidentifiable and can never match any provider issue.
///
/// Fractions (`1/2`, `½`), point-one labels (`1.MU`), annual labels
/// (`Annual 1`) and plain integers (`1`) each get a distinct key; `1/2` and
/// `½` share a key. An empty label never matches.
pub fn label_key(value: &str) -> String {
    cm_normalize_issue_label(value).canonical
}

#[allow(dead_code)]
/// Whether two labels name the same issue (exact or equivalent normalization).
pub fn labels_match(local: &str, provider: &str) -> bool {
    matches!(
        compare_issue_labels(local, provider),
        LabelMatch::Exact | LabelMatch::Equivalent
    )
}

/// Whether a label has no canonical key and can never match.
pub fn is_unidentifiable(value: &str) -> bool {
    label_key(value).is_empty()
}

/// Whether a label is a special (non-plain-integer) issue label that should
/// be excluded from integer exact matching but stays individually actionable.
///
/// Preserves the commit file's existing policy exactly: empty labels and
/// labels with no ASCII digits are special; roman-numeral-only labels are
/// not special; word labels like `annual`/`hc` are special; labels with a
/// non-numeric trailing decimal suffix like `1.MU` are special. Point-one
/// (`1.MU`) and annual (`Annual 1`) labels receive a canonical key from the
/// shared normalizer but still stay `excluded_special` under the retained
/// Python-compatible policy. Only fractions like `1/2` and `½` move from
/// unidentifiable to a shared, matchable non-integer key.
pub fn is_special_issue(issue_number: &str) -> bool {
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

/// Whether a label is ambiguous: it has no canonical key and can never match.
pub fn is_ambiguous_issue(issue_number: &str) -> bool {
    is_unidentifiable(issue_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fraction_and_vulgar_fraction_share_a_key() {
        // #6342: `1/2` and `½` normalize to the same non-integer identity.
        assert_eq!(label_key("1/2"), label_key("½"));
        assert!(!label_key("1/2").is_empty());
    }

    #[test]
    fn distinct_identities_stay_distinct() {
        // #6342: `1`, `1.MU`, `Annual 1` and `1/2` are four distinct identities.
        let one = label_key("1");
        let point_one = label_key("1.MU");
        let annual = label_key("Annual 1");
        let half = label_key("1/2");
        assert_ne!(one, point_one);
        assert_ne!(one, annual);
        assert_ne!(one, half);
        assert_ne!(point_one, annual);
        assert_ne!(point_one, half);
        assert_ne!(annual, half);
    }

    #[test]
    fn half_is_distinct_from_integers() {
        assert_ne!(label_key("1/2"), label_key("1"));
        assert_ne!(label_key("1/2"), label_key("2"));
        assert_ne!(label_key("½"), label_key("1"));
        assert_ne!(label_key("½"), label_key("2"));
    }

    #[test]
    fn empty_label_never_matches() {
        assert!(label_key("").is_empty());
        assert!(label_key("   ").is_empty());
        assert!(is_unidentifiable(""));
        assert!(!labels_match("", "1"));
        assert!(!labels_match("1", ""));
    }

    #[test]
    fn fraction_labels_match() {
        assert!(labels_match("1/2", "½"));
        assert!(labels_match("½", "1/2"));
        assert!(!labels_match("1/2", "1"));
        assert!(!labels_match("1/2", "2"));
        assert!(!labels_match("1.MU", "1"));
        assert!(!labels_match("Annual 1", "1"));
    }

    #[test]
    fn special_labels_stay_excluded() {
        // #6342: the existing special-label policy is preserved.
        assert!(is_special_issue("Annual 1"));
        assert!(is_special_issue("1.MU"));
        assert!(is_special_issue("½"));
        assert!(is_special_issue(""));
        assert!(!is_special_issue("1"));
        assert!(!is_special_issue("1/2"));
    }

    #[test]
    fn ambiguous_labels_have_no_key() {
        assert!(is_ambiguous_issue(""));
        assert!(!is_ambiguous_issue("1"));
        assert!(!is_ambiguous_issue("1/2"));
        assert!(!is_ambiguous_issue("½"));
    }
}
