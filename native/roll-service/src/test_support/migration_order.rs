//! Migration filename ordering for the canonical test schema.

/// Numeric sort key for a migration filename: the number after the
/// one-character `V` (legacy versioned) or `U` (unversioned epoch-seconds)
/// prefix, so `V24__x.sql` sorts as 24 and `U1790000000__x.sql` as
/// 1_790_000_000 — every legacy `V<n>` file stays below any `U<epoch>` file.
pub(super) fn migration_sort_key(file_name: &str) -> Option<u64> {
    let rest = match file_name.as_bytes().first() {
        Some(b'V') | Some(b'U') => &file_name[1..],
        _ => return None,
    };
    rest.split("__").next()?.parse::<u64>().ok()
}

#[cfg(test)]
mod tests {
    use super::migration_sort_key;

    #[test]
    fn migration_sort_keys_parse_both_prefixes() {
        // Both migration prefixes sort numerically: legacy `V<n>` history
        // stays below unversioned `U<epoch-seconds>` files.
        assert_eq!(migration_sort_key("V1__baseline.sql"), Some(1));
        assert_eq!(
            migration_sort_key("V24__reader_history_protection.sql"),
            Some(24)
        );
        assert_eq!(
            migration_sort_key("U1790000000__roll_tag_filters.sql"),
            Some(1_790_000_000)
        );
        assert_eq!(migration_sort_key("X1__unknown_prefix.sql"), None);
        assert_eq!(migration_sort_key("U__no_number.sql"), None);
    }
}
