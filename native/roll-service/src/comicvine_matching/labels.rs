//! Shared issue-label identity rules for ComicVine candidate matching.
//!
//! Local owned issue labels (`1/2`, `Annual 1`, `1.MU`) and ComicVine provider
//! issue labels (`½`, `annual #1`) must resolve to the same issue identity
//! before they are compared. The rules live here so the Queue bootstrap plan
//! and the durable commit row resolver share one normalizer instead of each
//! carrying a private copy, while the commit side keeps a thin adapter over
//! [`super::compare_issue_labels`].
//!
//! Identity rules:
//!
//! - `1/2`, `½` and `0.5` are the same non-integer issue; `1`, `1.MU`,
//!   `Annual 1` and `1/2` are four distinct identities.
//! - A label with no identifiable content (empty key) never matches anything,
//!   including another empty label.
//! - A fraction is never coerced to an integer.

/// A locally owned issue that has been normalized for identity comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedIssueLabel {
    pub raw: String,
    pub canonical: String,
    pub kind: LabelKind,
}

/// The normalized identity kind of an issue label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LabelKind {
    Numeric { value: String },
    Decimal { value: String },
    Fraction { numerator: u32, denominator: u32 },
    Annual { value: Option<String> },
    Special { value: Option<String> },
    PointOne { base: String, suffix: String },
    Text(String),
}

fn normalize_simple_label(value: &str) -> String {
    super::normalize_ws(&value.trim().trim_start_matches('#').to_lowercase())
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

fn simplify_fraction(numerator: u32, denominator: u32) -> Option<(u32, u32)> {
    if denominator == 0 {
        return None;
    }
    let divisor = gcd_u32(numerator, denominator);
    Some((numerator / divisor, denominator / divisor))
}

fn parse_fraction(value: &str) -> Option<(u32, u32)> {
    let s = normalize_simple_label(value)
        .replace('\u{00BD}', "1/2")
        .replace('\u{00BC}', "1/4")
        .replace('\u{00BE}', "3/4");
    let (n, d) = s.split_once('/')?;
    let n = n.trim().parse::<u32>().ok()?;
    let d = d.trim().parse::<u32>().ok()?;
    simplify_fraction(n, d)
}

/// Collapse a US-style thousands-separated integer (`1,000` / `1,234,567`)
/// into its digit form. Returns `None` when the group pattern is not a valid
/// thousands grouping, so `1,2,3` is not silently reinterpreted as `123`.
fn collapse_thousands_separators(s: &str) -> Option<String> {
    if !s.contains(',') {
        return Some(s.to_string());
    }
    let groups: Vec<&str> = s.split(',').collect();
    let valid = !groups.is_empty()
        && (1..=3).contains(&groups[0].len())
        && groups[0].bytes().all(|b| b.is_ascii_digit())
        && groups[1..]
            .iter()
            .all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()));
    if valid {
        Some(groups.concat())
    } else {
        None
    }
}

fn parse_numeric(value: &str) -> Option<String> {
    let s = collapse_thousands_separators(&normalize_simple_label(value))?;
    if s.is_empty() {
        return None;
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        let trimmed = s.trim_start_matches('0');
        return Some(if trimmed.is_empty() {
            "0".to_string()
        } else {
            trimmed.to_string()
        });
    }
    if let Some((a, b)) = s.split_once('.') {
        if !a.is_empty()
            && !b.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
        {
            let a_trim = a.trim_start_matches('0');
            let a_norm = if a_trim.is_empty() { "0" } else { a_trim };
            let b_trim = b.trim_end_matches('0');
            if b_trim.is_empty() {
                return Some(a_norm.to_string());
            }
            return Some(format!("{a_norm}.{b_trim}"));
        }
    }
    None
}

fn parse_point_one(value: &str) -> Option<(String, String)> {
    let s = normalize_simple_label(value);
    let (base, suffix) = s.split_once('.')?;
    let base_norm = parse_numeric(base)?;
    let suffix_norm = normalize_simple_label(suffix).replace(|c: char| !c.is_alphanumeric(), "");
    if suffix_norm.is_empty() || suffix_norm.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((base_norm, suffix_norm.to_uppercase()))
}

fn extract_prefixed_number(prefix: &str, value: &str) -> Option<Option<String>> {
    let s = normalize_simple_label(value);
    let rest = s.strip_prefix(prefix)?;
    let rest = rest.trim_start_matches([' ', '#', '-', ':']).trim();
    if rest.is_empty() {
        return Some(None);
    }
    if let Some(n) = parse_numeric(rest) {
        return Some(Some(n));
    }
    let cleaned = rest.replace(|c: char| !c.is_alphanumeric(), "");
    if cleaned.is_empty() {
        Some(None)
    } else {
        Some(Some(cleaned.to_uppercase()))
    }
}

/// Normalize an owned or provider issue label into its canonical identity and
/// kind. Fractions stay fractions; they are never coerced to integers.
pub fn normalize_issue_label(value: &str) -> NormalizedIssueLabel {
    let raw = value.to_string();
    let simple = normalize_simple_label(value);
    if simple.is_empty() {
        return NormalizedIssueLabel {
            raw,
            canonical: String::new(),
            kind: LabelKind::Text(String::new()),
        };
    }
    if let Some((n, d)) = parse_fraction(&simple) {
        return NormalizedIssueLabel {
            canonical: format!("{n}/{d}"),
            raw,
            kind: LabelKind::Fraction {
                numerator: n,
                denominator: d,
            },
        };
    }
    if let Some((base, suffix)) = parse_point_one(&simple) {
        return NormalizedIssueLabel {
            canonical: format!("{base}.{suffix}"),
            raw,
            kind: LabelKind::PointOne { base, suffix },
        };
    }
    if let Some(number) = parse_numeric(&simple) {
        let kind = if number.contains('.') {
            LabelKind::Decimal {
                value: number.clone(),
            }
        } else {
            LabelKind::Numeric {
                value: number.clone(),
            }
        };
        return NormalizedIssueLabel {
            canonical: number,
            raw,
            kind,
        };
    }
    if let Some(num) = extract_prefixed_number("annual", &simple) {
        return NormalizedIssueLabel {
            canonical: match &num {
                Some(n) => format!("annual {n}"),
                None => "annual".to_string(),
            },
            raw,
            kind: LabelKind::Annual { value: num },
        };
    }
    if let Some(num) = extract_prefixed_number("special", &simple) {
        return NormalizedIssueLabel {
            canonical: match &num {
                Some(n) => format!("special {n}"),
                None => "special".to_string(),
            },
            raw,
            kind: LabelKind::Special { value: num },
        };
    }
    NormalizedIssueLabel {
        canonical: simple.clone(),
        raw,
        kind: LabelKind::Text(simple),
    }
}

/// How two normalized issue labels compare: identical identity, supported
/// equivalent, or no match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelMatch {
    Exact,
    Equivalent,
    None,
}

/// Compare two pre-normalized labels. Equivalent to comparing raw labels
/// through [`compare_issue_labels`] but reuses labels the caller already
/// normalized, so callers matching one label against many candidates do not
/// re-parse their inputs.
pub fn compare_normalized_issue_labels(
    l: &NormalizedIssueLabel,
    p: &NormalizedIssueLabel,
) -> LabelMatch {
    if l.canonical.is_empty() || p.canonical.is_empty() {
        return LabelMatch::None;
    }
    if l.canonical == p.canonical {
        return LabelMatch::Exact;
    }
    match (&l.kind, &p.kind) {
        (LabelKind::Numeric { value: a }, LabelKind::Decimal { value: b })
        | (LabelKind::Decimal { value: a }, LabelKind::Numeric { value: b }) => {
            if normalize_decimal(a) == normalize_decimal(b) {
                LabelMatch::Equivalent
            } else {
                LabelMatch::None
            }
        }
        (
            LabelKind::PointOne {
                base: ab,
                suffix: asuf,
            },
            LabelKind::PointOne {
                base: bb,
                suffix: bsuf,
            },
        ) => {
            if ab == bb && asuf == bsuf {
                LabelMatch::Exact
            } else {
                LabelMatch::None
            }
        }
        (
            LabelKind::Fraction {
                numerator: an,
                denominator: ad,
            },
            LabelKind::Fraction {
                numerator: bn,
                denominator: bd,
            },
        ) => {
            if an * bd == bn * ad {
                LabelMatch::Equivalent
            } else {
                LabelMatch::None
            }
        }
        (
            LabelKind::Fraction {
                numerator,
                denominator,
            },
            LabelKind::Decimal { value },
        )
        | (
            LabelKind::Decimal { value },
            LabelKind::Fraction {
                numerator,
                denominator,
            },
        ) => {
            if decimal_matches_fraction(value, *numerator, *denominator) {
                LabelMatch::Equivalent
            } else {
                LabelMatch::None
            }
        }
        (LabelKind::Annual { value: a }, LabelKind::Annual { value: b })
        | (LabelKind::Special { value: a }, LabelKind::Special { value: b }) => {
            if a == b {
                LabelMatch::Exact
            } else {
                LabelMatch::None
            }
        }
        (LabelKind::Text(a), LabelKind::Text(b)) => {
            if a == b {
                LabelMatch::Exact
            } else {
                LabelMatch::None
            }
        }
        _ => LabelMatch::None,
    }
}

/// Compare two raw labels with the shared matcher. Prefer
/// [`compare_normalized_issue_labels`] when one side is matched against many
/// candidates.
pub fn compare_issue_labels(local: &str, provider: &str) -> LabelMatch {
    compare_normalized_issue_labels(
        &normalize_issue_label(local),
        &normalize_issue_label(provider),
    )
}

fn normalize_decimal(value: &str) -> String {
    if let Some((a, b)) = value.split_once('.') {
        let a_trim = a.trim_start_matches('0');
        let a_norm = if a_trim.is_empty() { "0" } else { a_trim };
        let b_trim = b.trim_end_matches('0');
        if b_trim.is_empty() {
            a_norm.to_string()
        } else {
            format!("{a_norm}.{b_trim}")
        }
    } else {
        super::parse_numeric(value).unwrap_or_else(|| value.to_string())
    }
}

fn decimal_matches_fraction(value: &str, numerator: u32, denominator: u32) -> bool {
    let Some((int_part, frac_part)) = normalize_decimal(value)
        .split_once('.')
        .map(|(a, b)| (a.to_string(), b.to_string()))
    else {
        // integer decimal like "1" - only matches n/d if exact
        if let Ok(int_val) = normalize_decimal(value).parse::<i64>() {
            return int_val * denominator as i64 == numerator as i64;
        }
        return false;
    };
    // Compare value == numerator/denominator by cross-multiplying with decimal scale.
    let scale = 10_i64.pow(frac_part.len() as u32);
    let Ok(int_val) = int_part.parse::<i64>() else {
        return false;
    };
    let Ok(frac_val) = frac_part.parse::<i64>() else {
        return false;
    };
    let scaled = int_val.saturating_mul(scale).saturating_add(frac_val);
    scaled.saturating_mul(denominator as i64) == (numerator as i64).saturating_mul(scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(value: &str) -> NormalizedIssueLabel {
        normalize_issue_label(value)
    }

    #[test]
    fn half_forms_are_one_identity() {
        let half = label("1/2");
        for other in ["½", "0.5", "2/4"] {
            assert!(
                compare_issue_labels(other, "1/2") == LabelMatch::Exact
                    || compare_issue_labels(other, "1/2") == LabelMatch::Equivalent,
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
                        compare_issue_labels(a.raw.as_str(), b.raw.as_str()) == LabelMatch::None,
                        "{:?} must not match {:?}",
                        a.canonical,
                        b.canonical
                    );
                }
            }
        }
        assert_eq!(compare_issue_labels("1/2", "2"), LabelMatch::None);
        assert_eq!(compare_issue_labels("½", "1"), LabelMatch::None);
        assert_eq!(compare_issue_labels("½", "2"), LabelMatch::None);
    }

    #[test]
    fn a_fraction_never_coerces_to_an_integer() {
        assert_ne!(label("1/2").canonical, label("1").canonical);
        assert_ne!(label("1/2").canonical, label("0").canonical);
        assert_ne!(label("3/2").canonical, label("1").canonical);
        assert_eq!(compare_issue_labels("1/2", "1"), LabelMatch::None);
    }

    #[test]
    fn empty_labels_never_match() {
        let empty_a = label("");
        let empty_b = label("   ");
        let half = label("1/2");
        assert!(super::super::super::NormalizedIssueLabel {
            raw: String::new(),
            canonical: String::new(),
            kind: LabelKind::Text(String::new()),
        }
        .canonical
            .is_empty());
        assert!(label("").canonical.is_empty());
        assert!(label("   ").canonical.is_empty());
        assert_eq!(compare_issue_labels("", "   "), LabelMatch::None);
        assert_eq!(compare_issue_labels("", "1/2"), LabelMatch::None);
        assert!(compare_issue_labels("", "1/2") == LabelMatch::None);
        assert_eq!(compare_normalized_issue_labels(&half, &half), LabelMatch::Exact);
    }

    #[test]
    fn pairwise_match_covers_supported_equivalents() {
        let half = label("1/2");
        let candidates = vec![label("½"), label("0.5"), label("1")];
        assert_eq!(
            candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| {
                    compare_normalized_issue_labels(&half, c) != LabelMatch::None
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(equivalent_counts(&candidates), vec![2, 2, 1]);
    }

    fn equivalent_counts(labels: &[NormalizedIssueLabel]) -> Vec<usize> {
        let mut counts = vec![0; labels.len()];
        for (i, label) in labels.iter().enumerate() {
            if label.canonical.is_empty() {
                continue;
            }
            counts[i] = labels
                .iter()
                .filter(|candidate| {
                    compare_normalized_issue_labels(label, candidate) != LabelMatch::None
                })
                .count();
        }
        counts
    }
}
