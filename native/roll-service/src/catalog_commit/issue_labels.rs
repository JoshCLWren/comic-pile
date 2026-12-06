//! Issue-label normalization for series-mapping preview classification.
//!
//! Split out of `catalog_commit.rs` to keep that module under its file-size
//! ratchet cap. Mirrors Python `catalog.py`'s stable preview classification and
//! dedupe rules, extended for fractions and point-ones (#5434).

use crate::comicvine_matching::{normalize_simple_label, parse_fraction, parse_point_one};

pub(super) fn normalize_issue_number(value: &str) -> String {
    let stripped = normalize_simple_label(value);

    // Fractions: ½ → 1/2, ¼ → 1/4, ¾ → 3/4, or "1/2" → "1/2". Never collapsed
    // to an integer: #1/2 stays distinct from #1 and #2 (#5434).
    if let Some((n, d)) = parse_fraction(&stripped) {
        return format!("{n}/{d}");
    }

    // Point-ones: "1.MU" → "1.mu". Distinct from the base integer (#5434).
    if let Some((base, suffix)) = parse_point_one(&stripped) {
        return format!("{base}.{suffix}");
    }

    // Pure integers
    if !stripped.is_empty() && stripped.bytes().all(|b| b.is_ascii_digit()) {
        let trimmed = stripped.trim_start_matches('0');
        return if trimmed.is_empty() {
            "0".to_string()
        } else {
            trimmed.to_string()
        };
    }

    // Comma-grouped integers: "1,000" → "1000"
    let groups: Vec<&str> = stripped.split(',').collect();
    if groups.len() > 1
        && (1..=3).contains(&groups[0].len())
        && groups[0].bytes().all(|b| b.is_ascii_digit())
        && groups[1..]
            .iter()
            .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
    {
        return groups.join("");
    }

    // Decimals: "1.0" → "1", "0.5" → "0.5"
    if let Some((a, b)) = stripped.split_once('.') {
        if !a.is_empty()
            && !b.is_empty()
            && a.bytes().all(|c| c.is_ascii_digit())
            && b.bytes().all(|c| c.is_ascii_digit())
        {
            let a_trim = a.trim_start_matches('0');
            let a_norm = if a_trim.is_empty() { "0" } else { a_trim };
            let b_trim = b.trim_end_matches('0');
            if b_trim.is_empty() {
                return a_norm.to_string();
            }
            return format!("{a_norm}.{b_trim}");
        }
    }

    String::new()
}

pub(super) fn is_special_issue(issue_number: &str) -> bool {
    let stripped = issue_number.trim().to_lowercase();
    if stripped.is_empty() {
        return true;
    }
    // Fractions and point-ones are numeric labels, not special issues (#5434).
    if parse_fraction(&stripped).is_some() || parse_point_one(&stripped).is_some() {
        return false;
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
    // Python treats a nonnumeric trailing decimal suffix as special.
    stripped
        .rsplit_once('.')
        .is_some_and(|(_, tail)| !tail.is_empty() && !tail.bytes().any(|c| c.is_ascii_digit()))
}

pub(super) fn is_ambiguous_issue(issue_number: &str) -> bool {
    normalize_issue_number(issue_number).is_empty()
}
