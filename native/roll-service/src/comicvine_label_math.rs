//! Small integer/label math helpers shared by the issue-label normalizer.
//! Split out of `comicvine_matching.rs` to keep both files under the line
//! cap; these helpers are pure and carry no provider state.

/// Greatest common divisor of two `u32` values; never returns 0.
pub(crate) fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Reduce a fraction to lowest terms. `None` when the denominator is zero.
pub(crate) fn simplify_fraction(numerator: u32, denominator: u32) -> Option<(u32, u32)> {
    if denominator == 0 {
        return None;
    }
    let divisor = gcd_u32(numerator, denominator);
    Some((numerator / divisor, denominator / divisor))
}

/// Collapse a US-style thousands-separated integer (`1,000` / `1,234,567`)
/// into its digit form. Returns `None` when the group pattern is not a valid
/// thousands grouping, so `1,2,3` is not silently reinterpreted as `123`.
pub(crate) fn collapse_thousands_separators(s: &str) -> Option<String> {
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

/// Collapse runs of ASCII whitespace into single spaces.
pub(crate) fn normalize_ws(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lowercase, `#`-stripped, whitespace-collapsed label text with no other
/// interpretation applied.
pub(crate) fn normalize_simple_label(value: &str) -> String {
    normalize_ws(&value.trim().trim_start_matches('#').to_lowercase())
}

/// Parse a fractional issue label (`1/2`, `½`, …) into a reduced `(n, d)`
/// pair. Never returns a zero denominator.
pub(crate) fn parse_fraction(value: &str) -> Option<(u32, u32)> {
    let s = normalize_simple_label(value)
        .replace('\u{00BD}', "1/2")
        .replace('\u{00BC}', "1/4")
        .replace('\u{00BE}', "3/4");
    let (n, d) = s.split_once('/')?;
    let n = n.trim().parse::<u32>().ok()?;
    let d = d.trim().parse::<u32>().ok()?;
    simplify_fraction(n, d)
}
