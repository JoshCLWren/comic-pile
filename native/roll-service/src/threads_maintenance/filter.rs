//! Queue browser filter tokens and their SQL predicates (#6204, #7828).
//!
//! Maintenance filters select issues by mapping and cover state. Reading-order
//! filters (`upcoming`, `blocked`, `ready`) select series by the canonical
//! evaluated reading order, never the stored `is_blocked` column.

use crate::ApiError;

/// Browse selection for the Queue collection.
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
    /// Queued series that have a next issue and are not eligible to read
    /// now, using the same evaluated reading-order candidates as the blocked
    /// mark and Roll. A series with no next issue is in neither this filter
    /// nor [`Self::Ready`].
    Blocked,
    /// Queued series that are eligible to read now.
    Ready,
}

impl QueueBrowseFilter {
    /// Parse the `browse` query value, rejecting unknown tokens.
    pub fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        match raw.map(str::trim) {
            None | Some("") | Some("all") => Ok(Self::All),
            Some("unmapped") => Ok(Self::Unmapped),
            Some("missing_cover") => Ok(Self::MissingCover),
            Some("upcoming") => Ok(Self::Upcoming),
            Some("blocked") => Ok(Self::Blocked),
            Some("ready") => Ok(Self::Ready),
            Some(_) => Err(ApiError::Unprocessable(
                "browse must be one of: all, unmapped, missing_cover, upcoming, blocked, ready"
                    .to_string(),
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
            Self::Blocked => "blocked",
            Self::Ready => "ready",
        }
    }

    pub(crate) fn predicate(self, alias: &str) -> String {
        match self {
            Self::All | Self::Upcoming | Self::Blocked | Self::Ready => "FALSE".to_string(),
            Self::Unmapped => format!("NOT {alias}.has_confirmed_identity"),
            Self::MissingCover => format!("{alias}.cover_url IS NULL"),
        }
    }

    /// Predicate over the raw issue-cover join used when ranking affected rows
    /// inside the maintenance projection. The `maintenance_issue` CTE has no
    /// `mi` alias yet, so this mirrors `predicate` against its source columns.
    pub(crate) fn source_predicate(self) -> String {
        match self {
            Self::All | Self::Upcoming | Self::Blocked | Self::Ready => "FALSE".to_string(),
            Self::Unmapped => "NOT confirmed.has_confirmed_identity".to_string(),
            Self::MissingCover => "ic.cover_url IS NULL".to_string(),
        }
    }

    /// Row and filtered-count predicate shared by the page statement. The
    /// reading-order tokens select on `candidates_param`, the same evaluated
    /// eligible-thread array that ranks blocked rows, so the filter cannot
    /// disagree with the blocked mark or Roll. `blocked_param` is the queued
    /// series that have a next issue and are not candidates, so a series with
    /// no next issue belongs to neither filter.
    pub(crate) fn page_filter(self, candidates_param: &str, blocked_param: &str) -> String {
        let blocked = if self == Self::Blocked {
            format!("AND t.id = ANY({blocked_param}::int[])")
        } else {
            // Every other query still binds the parameter as a no-op so the
            // shared statement always has a consumer for the placeholder.
            format!(
                "AND (cardinality({blocked_param}::int[]) = 0 \
                 OR t.id = ANY({blocked_param}::int[]))"
            )
        };
        match self {
            Self::All | Self::Upcoming | Self::Blocked => blocked,
            Self::Ready => format!("{blocked} AND t.id = ANY({candidates_param}::int[])"),
            Self::Unmapped | Self::MissingCover => {
                let predicate = match self {
                    Self::Unmapped => "NOT confirmed.has_confirmed_identity",
                    Self::MissingCover => "confirmed.cover_url IS NULL",
                    Self::All | Self::Upcoming | Self::Blocked | Self::Ready => unreachable!(),
                };
                format!(
                    "{blocked} AND EXISTS ( \
                     SELECT 1 FROM issues i \
                     LEFT JOIN LATERAL ({}) confirmed ON true \
                     WHERE i.thread_id = t.id \
                       AND i.merged_into_issue_id IS NULL \
                       AND {predicate})",
                    super::cover::confirmed_issue_lateral("i")
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sql::build_threads_sql;
    use super::*;

    #[test]
    fn browse_filter_parses_only_canonical_tokens() {
        assert_eq!(
            QueueBrowseFilter::parse(None).unwrap(),
            QueueBrowseFilter::All
        );
        for (raw, expected) in [
            ("unmapped", QueueBrowseFilter::Unmapped),
            ("missing_cover", QueueBrowseFilter::MissingCover),
            ("upcoming", QueueBrowseFilter::Upcoming),
            ("blocked", QueueBrowseFilter::Blocked),
            ("ready", QueueBrowseFilter::Ready),
        ] {
            assert_eq!(QueueBrowseFilter::parse(Some(raw)).unwrap(), expected);
            assert_eq!(expected.as_str(), raw);
        }
        assert_eq!(
            QueueBrowseFilter::parse(Some("missing"))
                .unwrap_err()
                .detail(),
            "browse must be one of: all, unmapped, missing_cover, upcoming, blocked, ready"
        );
    }

    #[test]
    fn blocked_and_ready_filters_select_on_the_evaluated_candidates() {
        let sets = super::super::sql::SetBinds {
            upcoming: "$8",
            blocked: "$9",
            tags: "$10",
        };
        let blocked = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::Blocked,
            sets,
        );
        let ready = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::Ready,
            sets,
        );
        // Rows and the authoritative filtered count share one predicate.
        assert_eq!(blocked.matches("AND t.id = ANY($9::int[])").count(), 2);
        assert!(!blocked.contains("cardinality($9::int[])"));
        assert!(!blocked.contains("t.id = ANY($7::int[])"));
        assert_eq!(ready.matches("AND t.id = ANY($7::int[])").count(), 2);
        assert_eq!(
            ready
                .matches("AND (cardinality($9::int[]) = 0 OR t.id = ANY($9::int[]))")
                .count(),
            2
        );
        // Reading-order filters are not maintenance defects: no affected rows.
        for sql in [&blocked, &ready] {
            assert!(sql.contains("WHERE FALSE AND mi.issue_rank <= 50"));
            assert!(!sql.contains("{browse_filter}"));
        }
    }

    #[test]
    fn other_filters_do_not_add_the_reading_order_predicate() {
        let all = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::All,
            super::super::sql::SetBinds {
                upcoming: "$8",
                blocked: "$9",
                tags: "$10",
            },
        );
        assert!(!all.contains("t.id = ANY($7::int[])"));
        // The blocked set is still consumed as a no-op in every other query.
        assert_eq!(
            all.matches("AND (cardinality($9::int[]) = 0 OR t.id = ANY($9::int[]))")
                .count(),
            2
        );
    }
}
