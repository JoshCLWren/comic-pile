//! Compact display projection of ComicVine series metadata for release
//! subscriptions.
//!
//! Provider metadata now lives in typed `comicvine_volumes` columns
//! (`name`, `publisher_name`, `start_year`, `issue_count`). These helpers
//! project the fields the Reading List release-subscription responses expose
//! and keep the blank-value rules in one place.

/// Project ComicVine volume columns into the release-subscription field tuple,
/// keeping the output shape. Blank strings are treated as absent, matching the
/// previous JSON parsing's handling of missing values.
pub(super) fn provider_fields(
    title: Option<&str>,
    publisher: Option<&str>,
    start_year: Option<i32>,
    issue_count: Option<i32>,
) -> (Option<String>, Option<String>, Option<i32>, Option<i32>) {
    let title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string);
    let publisher = publisher
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string);
    (title, publisher, start_year, issue_count)
}

#[cfg(test)]
mod parity_tests;

#[cfg(test)]
mod tests {
    use super::provider_fields;

    #[test]
    fn provider_fields_reads_volume_columns() {
        let (title, publisher, year, count) =
            provider_fields(Some("Saga"), Some("Image"), Some(2012), Some(54));
        assert_eq!(title.as_deref(), Some("Saga"));
        assert_eq!(publisher.as_deref(), Some("Image"));
        assert_eq!(year, Some(2012));
        assert_eq!(count, Some(54));
    }

    #[test]
    fn provider_fields_treats_blank_and_missing_as_absent() {
        let (title, publisher, year, count) =
            provider_fields(Some("  "), Some(""), None, None);
        assert_eq!(title, None);
        assert_eq!(publisher, None);
        assert_eq!(year, None);
        assert_eq!(count, None);
    }

    #[test]
    fn provider_fields_passes_years_and_counts_through() {
        let (title, publisher, year, count) =
            provider_fields(None, None, Some(0), Some(0));
        assert_eq!(title, None);
        assert_eq!(publisher, None);
        assert_eq!(year, Some(0));
        assert_eq!(count, Some(0));
    }
}
