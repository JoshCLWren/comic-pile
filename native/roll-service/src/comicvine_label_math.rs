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
