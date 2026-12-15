//! Display normalization for CBL issue numbers.
//!
//! CBL source data can store a raw label (for example "Alpha flight annual 1")
//! instead of a parsed issue number. Stripping an embedded series title prefix
//! and normalizing annual/special tokens keeps adopted labels readable.

#![forbid(unsafe_code)]

/// Normalize an issue number for display when CBL source data stored a raw
/// label instead of a parsed issue number.
pub(crate) fn normalize_issue_number_display(raw: &str, series_title: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return trimmed.to_string();
    }

    let raw_tokens: Vec<&str> = trimmed.split_whitespace().collect();
    let series_tokens: Vec<&str> = series_title.split_whitespace().collect();
    let mut candidate = trimmed.to_string();
    if !series_tokens.is_empty() && raw_tokens.len() >= series_tokens.len() {
        let prefix_matches = raw_tokens[..series_tokens.len()]
            .iter()
            .zip(series_tokens.iter())
            .all(|(raw_token, series_token)| {
                raw_token.to_lowercase() == series_token.to_lowercase()
            });
        if prefix_matches {
            candidate = raw_tokens[series_tokens.len()..].join(" ");
        }
    }

    if candidate.trim().is_empty() {
        return trimmed.to_string();
    }

    // Normalize "annual 1", "annual #1", "special 1" etc. to title case.
    let collapsed = candidate.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_lowercase();
    for prefix in ["annual", "special", "one-shot", "one shot"] {
        if lower == prefix {
            return capitalize_first(&collapsed);
        }
        let rest = lower.strip_prefix(prefix).unwrap_or("");
        if !rest.is_empty() {
            let rest_trimmed = rest.trim_start_matches([' ', '#', '-', ':']).trim();
            if !rest_trimmed.is_empty()
                && rest_trimmed
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c.is_ascii_alphabetic())
            {
                return format!("{} {}", capitalize_first(prefix), rest_trimmed);
            }
        }
    }

    collapsed
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_issue_number_display;

    #[test]
    fn normalizes_raw_cbl_annual_label_embedded_as_issue_number() {
        assert_eq!(
            normalize_issue_number_display("Alpha flight annual 1", "Alpha Flight"),
            "Annual 1"
        );
    }

    #[test]
    fn preserves_ordinary_issue_numbers() {
        assert_eq!(normalize_issue_number_display("1", "Alpha Flight"), "1");
        assert_eq!(
            normalize_issue_number_display("Annual 2", "Alpha Flight Annual"),
            "Annual 2"
        );
    }

    #[test]
    fn strips_series_prefix_from_embedded_label() {
        assert_eq!(
            normalize_issue_number_display("Alpha Flight Annual 1", "Alpha Flight Annual"),
            "1"
        );
    }
}
