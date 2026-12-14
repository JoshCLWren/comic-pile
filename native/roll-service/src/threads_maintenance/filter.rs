//! Queue maintenance filter tokens and their issue-level SQL predicates (#6204).

use crate::ApiError;

/// Issue-level maintenance browse selection for the Queue collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueBrowseFilter {
    #[default]
    All,
    Unmapped,
    MissingCover,
    /// Future unread on-sale issues, including issues after a released
    /// frontier. The thread-id predicate is supplied by the reading projection
    /// so it shares the canonical Chicago as-of day and exclusion rules.
    Upcoming,
}

impl QueueBrowseFilter {
    /// Parse the `browse` query value, rejecting unknown tokens.
    pub fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        match raw.map(str::trim) {
            None | Some("") | Some("all") => Ok(Self::All),
            Some("unmapped") => Ok(Self::Unmapped),
            Some("missing_cover") => Ok(Self::MissingCover),
            Some("upcoming") => Ok(Self::Upcoming),
            Some(_) => Err(ApiError::Unprocessable(
                "browse must be one of: all, unmapped, missing_cover, upcoming".to_string(),
            )),
        }
    }

    /// Stable token used in the opaque cursor and query key.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unmapped => "unmapped",
            Self::MissingCover => "missing_cover",
            Self::Upcoming => "upcoming",
        }
    }

    pub(crate) fn predicate(self, alias: &str) -> String {
        match self {
            Self::All | Self::Upcoming => "FALSE".to_string(),
            Self::Unmapped => format!("NOT {alias}.has_confirmed_identity"),
            Self::MissingCover => format!("{alias}.cover_url IS NULL"),
        }
    }

    /// Predicate over the raw issue-cover join used when ranking affected rows
    /// inside the maintenance projection. The `maintenance_issue` CTE has no
    /// `mi` alias yet, so this mirrors `predicate` against its source columns.
    pub(crate) fn source_predicate(self) -> String {
        match self {
            Self::All | Self::Upcoming => "FALSE".to_string(),
            Self::Unmapped => "NOT confirmed.has_confirmed_identity".to_string(),
            Self::MissingCover => "confirmed.cover_url IS NULL".to_string(),
        }
    }

    pub(crate) fn page_filter(self) -> String {
        if matches!(self, Self::All | Self::Upcoming) {
            return String::new();
        }
        let predicate = match self {
            Self::All | Self::Upcoming => unreachable!(),
            Self::Unmapped => "NOT confirmed.has_confirmed_identity",
            Self::MissingCover => "confirmed.cover_url IS NULL",
        };
        format!(
            "AND EXISTS ( \
                 SELECT 1 FROM issues i \
                 LEFT JOIN LATERAL ({}) confirmed ON true \
                 WHERE i.thread_id = t.id \
                   AND i.merged_into_issue_id IS NULL \
                   AND {predicate})",
            super::sql::confirmed_issue_lateral("i")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browse_filter_parses_only_canonical_tokens() {
        assert_eq!(
            QueueBrowseFilter::parse(None).unwrap(),
            QueueBrowseFilter::All
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("unmapped")).unwrap(),
            QueueBrowseFilter::Unmapped
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("missing_cover")).unwrap(),
            QueueBrowseFilter::MissingCover
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("upcoming")).unwrap(),
            QueueBrowseFilter::Upcoming
        );
        assert_eq!(
            QueueBrowseFilter::parse(Some("missing"))
                .unwrap_err()
                .detail(),
            "browse must be one of: all, unmapped, missing_cover, upcoming"
        );
    }
}
