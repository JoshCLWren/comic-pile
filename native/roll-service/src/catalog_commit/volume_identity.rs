//! Thread/volume identity comparison for the Queue series-mapping gate.
//!
//! The Queue bootstrap plan refuses a provider volume whose identity disagrees
//! with the owned thread title. Titles ComicPile generates itself carry
//! presentation decorations a real provider volume name never has: the "CBL: "
//! adoption prefix and a launch-year suffix, plus a " (run N)" disambiguator
//! when the reader adopts the same series twice (#6259). Stripping those
//! decorations keeps the gate strict about the name itself while accepting the
//! correct volume for an adoption-created series.

use serde_json::Value;
use unicode_casefold::UnicodeCaseFold;

/// One trailing decoration: a parenthesized launch year, a launch-year range, or
/// a "run" disambiguator. The `year` group only participates for the launch
/// year, so a range still reports its first year the way the previous gate did.
const VOLUME_TITLE_DECORATION: &str = r"(?i)\s*\((?:(?<year>\d{4})(?:-\d{4})?|run\s+\d+)\)\s*$";

/// Torn-down title plus the launch year the title declared, if any.
///
/// The comparison key drops the "CBL: " adoption prefix, any launch-year or
/// launch-year-range decoration, and a " (run N)" repeat marker; the launch
/// year is kept as evidence so two titles that both declare a year still have
/// to agree.
pub(crate) fn normalize_volume_title(value: &str) -> (String, Option<String>) {
    let decoration = regex::Regex::new(VOLUME_TITLE_DECORATION).ok();
    let mut text = value.to_string();
    let mut launch = None;
    while let Some(captures) = decoration.as_ref().and_then(|re| re.captures(&text)) {
        let Some(matched) = captures.get(0).map(|m| m.as_str().len()) else {
            break;
        };
        if matched == 0 {
            break;
        }
        if let Some(year) = captures.name("year") {
            launch = Some(year.as_str().to_string());
        }
        text.truncate(text.len() - matched);
    }
    let folded = text
        .case_fold()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let title = folded
        .strip_prefix("cbl:")
        .map(str::trim_start)
        .unwrap_or(&folded)
        .to_string();
    (title, launch)
}

/// Whether a thread title and a provider volume name name the same volume.
///
/// A disagreement between two declared launch years still rejects, and an empty
/// title on either side never matches. Punctuation and whitespace differences
/// (em dash versus colon, spaced hyphen, case, repeated whitespace) are
/// tolerated so a reader never has to rename their library to match ComicVine,
/// but semantic words are never dropped: "X-Men" and "X-Men Legacy" stay
/// distinct.
pub(crate) fn volume_identity_matches(thread_title: &str, volume_title: &str) -> bool {
    equivalent_title(thread_title, volume_title)
}

/// The provider volume recorded on a confirmed issue mapping, when available.
/// Both the Python-shaped `volume.id` and the flat `volume_id` key are read;
/// absence is never invented as volume evidence.
fn metadata_volume_id(metadata: Option<&Value>) -> Option<String> {
    let metadata = metadata?;
    let value = metadata
        .get("volume_id")
        .or_else(|| metadata.get("volume").and_then(|volume| volume.get("id")))?;
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|id| id.to_string()))
}

/// A confirmed mapping carrying a different provider volume is legitimate
/// mixed-volume thread membership (#6345), not a competing identity on the
/// same issue. It stays visible as already mapped outside the selected volume.
pub(crate) fn confirmed_mapping_outside_volume(row: &Value, series_external_id: &str) -> bool {
    metadata_volume_id(row.get("_identity_metadata"))
        .is_some_and(|volume_id| volume_id != series_external_id)
}

/// Whether two titles name the same volume, tolerant of punctuation and
/// whitespace differences while rejecting genuinely different names.
///
/// The decoration stripper runs first so adoption-created titles ("CBL: ...")
/// and launch-year/run suffixes are handled by `normalize_volume_title`; the
/// punctuation key then compares the bare name itself. Semantic words are
/// never dropped.
pub(crate) fn equivalent_title(thread_title: &str, volume_title: &str) -> bool {
    let (thread, thread_year) = normalize_volume_title(thread_title);
    let (volume, volume_year) = normalize_volume_title(volume_title);
    if thread.is_empty() || volume.is_empty() {
        return false;
    }
    if punctuation_key(&thread) != punctuation_key(&volume) {
        return false;
    }
    !matches!((thread_year, volume_year), (Some(a), Some(b)) if a != b)
}

/// Punctuation-tolerant comparison key: non-alphanumeric runs collapse to a
/// single space. Case and whitespace are already normalized by the caller.
fn punctuation_key(value: &str) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in value.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_adoption_titles_for_identity() {
        // #6259: adoption-created series titles carry the "CBL: " prefix and a
        // launch-year suffix, and a "(run N)" marker on a second adoption.
        assert_eq!(
            normalize_volume_title("CBL: Cosmic Odyssey (1988)"),
            ("cosmic odyssey".to_string(), Some("1988".to_string()))
        );
        assert_eq!(
            normalize_volume_title("CBL: Cosmic Odyssey (1988) (run 2)"),
            ("cosmic odyssey".to_string(), Some("1988".to_string()))
        );
        assert_eq!(
            normalize_volume_title("CBL: Cosmic Odyssey (run 3)"),
            ("cosmic odyssey".to_string(), None)
        );
        assert_eq!(
            normalize_volume_title("cbl:  Cosmic   Odyssey "),
            ("cosmic odyssey".to_string(), None)
        );
    }

    #[test]
    fn normalizes_provider_volume_titles_for_identity() {
        assert_eq!(
            normalize_volume_title("Cosmic Odyssey"),
            ("cosmic odyssey".to_string(), None)
        );
        assert_eq!(
            normalize_volume_title("Batman (1940)"),
            ("batman".to_string(), Some("1940".to_string()))
        );
        assert_eq!(
            normalize_volume_title("Batman (2011-2016)"),
            ("batman".to_string(), Some("2011".to_string()))
        );
        assert_eq!(
            normalize_volume_title("  Batman   Returns  "),
            ("batman returns".to_string(), None)
        );
    }

    #[test]
    fn adoption_titles_match_their_real_volume() {
        // #6259: the reported production rejection.
        assert!(volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Cosmic Odyssey"
        ));
        assert!(volume_identity_matches(
            "CBL: Cosmic Odyssey (1988) (run 2)",
            "Cosmic Odyssey"
        ));
        assert!(volume_identity_matches(
            "cbl: Mister Miracle",
            "Mister Miracle"
        ));
    }

    #[test]
    fn identity_still_rejects_different_names_and_years() {
        assert!(volume_identity_matches("Batman", "Batman (1940)"));
        assert!(volume_identity_matches("STRASSE", "Straße"));
        assert!(volume_identity_matches(
            "Batman (2011-2016)",
            "Batman (2011)"
        ));
        assert!(!volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Batman"
        ));
        assert!(!volume_identity_matches(
            "CBL: Cosmic Odyssey (1988) (run 2)",
            "Batman"
        ));
        assert!(!volume_identity_matches(
            "CBL: Batman (2011) (run 2)",
            "Batman (1940)"
        ));
        assert!(!volume_identity_matches("Batman (2011)", "Batman (1940)"));
        assert!(!volume_identity_matches("Green Lantern", "Batman (1940)"));
        assert!(!volume_identity_matches("", "Batman"));
        // A prefix is only stripped at the start of a title, never inside it.
        assert!(!volume_identity_matches("The cbl: Files", "The Files"));
    }

    #[test]
    fn equivalent_title_tolerates_punctuation_and_whitespace() {
        // #5434: em dash versus colon, case, repeated whitespace, spaced hyphen.
        assert!(equivalent_title("X-Men — Legacy", "X-Men: Legacy"));
        assert!(equivalent_title("X-Men — Legacy", "x-men: legacy"));
        assert!(equivalent_title("X-Men – Legacy", "X-Men: Legacy"));
        assert!(equivalent_title("X  Men   - Legacy", "X-Men: Legacy"));
        assert!(equivalent_title("X - Men - Legacy", "X-Men: Legacy"));
        assert!(equivalent_title("X-MEN: LEGACY", "x-men — legacy"));
    }

    #[test]
    fn equivalent_title_does_not_conflate_distinct_runs() {
        // Semantic words are never dropped: different titles stay distinct.
        assert!(!equivalent_title("X-Men", "X-Men Legacy"));
        assert!(!equivalent_title("X-Men Legacy", "X-Men"));
        assert!(!equivalent_title("X-Men", "X-Force"));
        assert!(!equivalent_title("Batman", "Batman (1940) Legacy"));
    }

    #[test]
    fn equivalent_title_preserves_year_disagreement() {
        assert!(!equivalent_title("Batman (2011)", "Batman (1940)"));
        // One side without a year is not a disagreement.
        assert!(equivalent_title("Batman", "Batman (1940)"));
    }

    #[test]
    fn equivalent_title_handles_adoption_decorations() {
        // #6259 regression: adoption-created titles still match the real volume.
        assert!(equivalent_title(
            "CBL: Cosmic Odyssey (1988) (run 2)",
            "Cosmic Odyssey"
        ));
        assert!(equivalent_title(
            "CBL: Cosmic Odyssey (1988)",
            "Cosmic Odyssey"
        ));
        assert!(!equivalent_title("CBL: Cosmic Odyssey (1988)", "Batman"));
    }
}
