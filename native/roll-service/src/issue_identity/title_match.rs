pub fn normalize_title_number(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Return the title with a trailing ` (YYYY)` volume-year suffix removed, or
/// `None` when the title does not end in exactly that shape (a four-digit,
/// ASCII-only year in parentheses preceded by whitespace).
pub(super) fn strip_trailing_volume_year(value: &str) -> Option<&str> {
    let inner = value.strip_suffix(')')?;
    let open = inner.rfind('(')?;
    let year = &inner[open + 1..];
    if year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit()) && inner[..open].ends_with(' ') {
        Some(inner[..open].trim_end())
    } else {
        None
    }
}

/// Normalize a series title for the title/number ownership fallback. A
/// trailing four-digit parenthesized volume year (`Nova (2007)`) is removed
/// so a CBL entry that omits the year still matches an owned thread titled
/// with it, and vice versa. Titles without a trailing year suffix normalize
/// exactly like [`normalize_title_number`].
pub fn normalize_series_title_for_match(value: &str) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    match strip_trailing_volume_year(&collapsed) {
        Some(stripped) => stripped.to_lowercase(),
        None => collapsed.to_lowercase(),
    }
}
