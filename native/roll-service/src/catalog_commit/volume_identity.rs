//! Series-title identity gate for the Queue bootstrap mapping preview.
//!
//! The gate compares an owned thread title with the selected ComicVine volume
//! name. Adoption-created titles are display labels rather than identity
//! evidence, so the normalization strips their decorations before comparison.

use unicode_casefold::UnicodeCaseFold;

fn normalize_volume_title(value: &str) -> (String, Option<String>) {
    // CBL adoption titles are reader-facing labels, not the series identity.
    // They carry a `CBL: ` source prefix and may append `(run N)` when another
    // volume already uses the same title (`issue_identity.rs`). Without
    // stripping those display decorations, the exact-title gate rejects the
    // correct volume for every adoption-created series (#6259).
    let without_run = regex::Regex::new(r"(?i)\s*\(run\s+\d+\)\s*$")
        .ok()
        .map(|regex| regex.replace(value, "").to_string())
        .unwrap_or_else(|| value.to_string());
    let trimmed = without_run.trim_start();
    let without_prefix = trimmed
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("cbl:"))
        .map(|_| trimmed[4..].trim_start())
        .unwrap_or(trimmed);
    // Python treats suffixes like "(1940)" and "(2011-2016)" as edition
    // evidence, preserving explicit disagreements between launch years.
    let suffix = regex::Regex::new(r"\s*\((\d{4})(?:-\d{4})?\)\s*$").ok();
    let launch = suffix
        .as_ref()
        .and_then(|regex| regex.captures(without_prefix))
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()));
    let stripped = suffix
        .as_ref()
        .map(|r| r.replace(without_prefix, ""))
        .map(|text| text.to_string())
        .unwrap_or_else(|| without_prefix.to_string());
    (
        stripped
            .case_fold()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        launch,
    )
}

pub(super) fn volume_identity_matches(thread_title: &str, volume_title: &str) -> bool {
    let (thread, thread_year) = normalize_volume_title(thread_title);
    let (volume, volume_year) = normalize_volume_title(volume_title);
    if thread.is_empty() || volume.is_empty() || thread != volume {
        return false;
    }
    !matches!((thread_year, volume_year), (Some(a), Some(b)) if a != b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_requires_the_same_title_and_compatible_launch_year() {
        assert!(volume_identity_matches("Batman", "Batman (1940)"));
        assert!(volume_identity_matches("STRASSE", "Straße"));
        assert!(volume_identity_matches(
            "Batman (2011-2016)",
            "Batman (2011)"
        ));
        assert!(!volume_identity_matches("Batman (2011)", "Batman (1940)"));
        assert!(!volume_identity_matches("Green Lantern", "Batman (1940)"));
        assert!(!volume_identity_matches("", "Batman"));
    }

    /// #6259: a CBL-adopted series title is a display label ("CBL: " plus a
    /// year/run suffix), not different series identity evidence. The correct
    /// provider volume must pass the Queue bootstrap gate, while a genuinely
    /// different title or conflicting launch year still fails.
    #[test]
    fn adoption_created_series_titles_match_their_source_volume() {
        assert!(volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Cosmic Odyssey"
        ));
        assert!(volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Cosmic Odyssey (1988)"
        ));
        assert!(volume_identity_matches(
            "cbl: cosmic odyssey (1988) (run 2)",
            "Cosmic Odyssey (1988)"
        ));
        assert!(volume_identity_matches(
            "CBL: Cosmic Odyssey (run 3)",
            "Cosmic Odyssey"
        ));
        assert!(!volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Cosmic Odyssey (1971)"
        ));
        assert!(!volume_identity_matches(
            "CBL: Cosmic Odyssey (1988)",
            "Mister Miracle (1971)"
        ));
        assert!(!volume_identity_matches("CBL: (1988)", "Cosmic Odyssey"));
    }
}
