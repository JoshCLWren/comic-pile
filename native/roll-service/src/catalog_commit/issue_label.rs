//! Issue-label normalization for series-mapping preview and commit plans.
//!
//! Queue bootstrap and commit revalidation must use the same non-integer
//! identities as exact-issue matching. Unknown prose remains unidentifiable;
//! structured annuals, specials, point-ones and fractions are never collapsed
//! to a base integer.

use crate::comicvine_matching::{normalize_issue_label, LabelKind};

pub(super) fn normalize_issue_number(value: &str) -> String {
    // Preserve the catalog's historical acceptance of a single trailing dot.
    let trimmed = value.trim();
    let value = trimmed.strip_suffix('.').unwrap_or(trimmed);
    let label = normalize_issue_label(value);
    match label.kind {
        LabelKind::Text(text) => normalize_comma_grouped_integer(&text).unwrap_or_default(),
        _ => label.canonical,
    }
}

fn normalize_comma_grouped_integer(value: &str) -> Option<String> {
    let groups: Vec<&str> = value.split(',').collect();
    if groups.len() > 1
        && (1..=3).contains(&groups[0].len())
        && groups[0].bytes().all(|b| b.is_ascii_digit())
        && groups[1..]
            .iter()
            .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
    {
        Some(groups.join(""))
    } else {
        None
    }
}

pub(super) fn is_special_issue(issue_number: &str) -> bool {
    let label = normalize_issue_label(issue_number);
    if matches!(
        label.kind,
        LabelKind::Annual { .. }
            | LabelKind::Special { .. }
            | LabelKind::Fraction { .. }
            | LabelKind::PointOne { .. }
    ) {
        return false;
    }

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

pub(super) fn is_ambiguous_issue(issue_number: &str) -> bool {
    normalize_issue_number(issue_number).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_labels_are_nonempty_and_distinct_from_integers() {
        assert_eq!(normalize_issue_number("1/2"), "1/2");
        assert_eq!(normalize_issue_number("½"), "1/2");
        assert_eq!(normalize_issue_number("# 1/2"), "1/2");
        assert_ne!(normalize_issue_number("1/2"), normalize_issue_number("1"));
        assert_ne!(normalize_issue_number("1/2"), normalize_issue_number("2"));
        assert!(!normalize_issue_number("1/2").is_empty());
    }

    #[test]
    fn structured_labels_keep_distinct_identities() {
        let labels = ["1", "1.MU", "Annual #1", "½", "Special 1"];
        let normalized: Vec<String> = labels
            .iter()
            .map(|value| normalize_issue_number(value))
            .collect();
        assert_eq!(normalized, ["1", "1.MU", "annual 1", "1/2", "special 1"]);
        for (index, left) in normalized.iter().enumerate() {
            assert!(!left.is_empty());
            for right in normalized.iter().skip(index + 1) {
                assert_ne!(left, right);
            }
        }
        assert!(!is_special_issue("Annual #1"));
        assert!(!is_special_issue("Special 1"));
        assert!(!is_special_issue("1.MU"));
    }

    #[test]
    fn existing_integer_decimal_and_unknown_label_behavior_is_preserved() {
        assert_eq!(normalize_issue_number("001"), "1");
        assert_eq!(normalize_issue_number("1."), "1");
        assert_eq!(normalize_issue_number("1.0"), "1");
        assert_eq!(normalize_issue_number("0.50"), "0.5");
        assert_eq!(normalize_issue_number("1,000"), "1000");
        assert_eq!(normalize_issue_number("not an issue"), "");
        assert_eq!(normalize_issue_number(""), "");
        assert!(is_special_issue("Trade Paperback"));
        assert!(is_special_issue("not an issue"));
    }
}
