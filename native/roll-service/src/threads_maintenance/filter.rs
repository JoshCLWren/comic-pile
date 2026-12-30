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

/// Most tag ids one Queue tag filter may name, matching the library search
/// facet bound so a request can never carry an unbounded id list.
const MAX_TAG_FILTER_IDS: usize = 20;

/// Parse the `tags` query value: comma-separated visible tag ids, any-match
/// (the library search OR rule). Ids are de-duplicated and sorted so the
/// cursor and query key see one canonical set regardless of input order.
pub fn parse_tag_filter_ids(raw: Option<&str>) -> Result<Vec<i32>, ApiError> {
    let mut ids: Vec<i32> = Vec::new();
    for part in raw.unwrap_or_default().split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let id: i32 = part
            .parse()
            .ok()
            .filter(|id| *id > 0)
            .ok_or_else(|| ApiError::BadRequest(format!("Invalid tag id '{part}'")))?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_TAG_FILTER_IDS {
        return Err(ApiError::BadRequest(format!(
            "At most {MAX_TAG_FILTER_IDS} tag filters are allowed"
        )));
    }
    ids.sort_unstable();
    Ok(ids)
}

/// Row and filtered-count predicate for the Queue tag filter (#8277).
///
/// Effective matching mirrors library search: a series-level assignment
/// matches the queued series, and an issue or Reading List assignment
/// matches only through an unread, unmerged issue of the series, so a tag
/// left on a previously read issue never surfaces the series. Only tags
/// visible to the reader count: global tags, or the reader's own private
/// tags. Several ids are OR-ed; the empty set is a no-op so every statement
/// still binds the parameter and cursor placeholders never move.
pub fn tag_filter_clause(param: &str) -> String {
    format!(
        "AND (cardinality({param}::int[]) = 0 OR EXISTS ( \
         SELECT 1 FROM tag_assignments_arc ta \
         JOIN tags tg ON tg.id = ta.tag_id \
           AND (tg.scope = 'global' OR tg.owner_user_id = (SELECT user_id FROM me)) \
         WHERE ta.tag_id = ANY({param}::int[]) \
           AND (ta.thread_id = t.id OR EXISTS ( \
             SELECT 1 FROM issues ti \
             WHERE ti.thread_id = t.id AND ti.status = 'unread' \
               AND ti.merged_into_issue_id IS NULL \
               AND (ta.issue_id = ti.id OR EXISTS ( \
                 SELECT 1 FROM custom_cbl_entries e \
                 JOIN custom_cbl_lists l ON l.id = e.list_id \
                   AND l.user_id = (SELECT user_id FROM me) \
                 WHERE e.issue_id = ti.id AND ta.custom_cbl_list_id = l.id))))))"
    )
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
        let blocked = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::Blocked,
            "$8",
            "$9",
            "$10",
        );
        let ready = build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            QueueBrowseFilter::Ready,
            "$8",
            "$9",
            "$10",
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
            "$8",
            "$9",
            "$10",
        );
        assert!(!all.contains("t.id = ANY($7::int[])"));
        // The blocked set is still consumed as a no-op in every other query.
        assert_eq!(
            all.matches("AND (cardinality($9::int[]) = 0 OR t.id = ANY($9::int[]))")
                .count(),
            2
        );
    }

    #[test]
    fn tag_filter_ids_parse_as_a_canonical_any_match_set() {
        assert_eq!(parse_tag_filter_ids(None).unwrap(), Vec::<i32>::new());
        assert_eq!(parse_tag_filter_ids(Some("")).unwrap(), Vec::<i32>::new());
        // Order and duplicates collapse so cursor and query key agree.
        assert_eq!(parse_tag_filter_ids(Some(" 9,3,9 ")).unwrap(), vec![3, 9]);
        for raw in ["abc", "0", "-2", "1.5"] {
            assert!(parse_tag_filter_ids(Some(raw)).is_err(), "{raw}");
        }
        let too_many = (1..=21)
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse_tag_filter_ids(Some(&too_many)).is_err());
    }

    #[test]
    fn tag_filter_clause_is_effective_visible_and_unread_scoped() {
        let clause = tag_filter_clause("$10");
        // Empty set stays a bound no-op; several ids OR through ANY.
        assert!(clause.contains("cardinality($10::int[]) = 0"));
        assert!(clause.contains("ta.tag_id = ANY($10::int[])"));
        // Private tags only count for their owner; global tags for everyone.
        assert!(
            clause.contains("tg.scope = 'global' OR tg.owner_user_id = (SELECT user_id FROM me)")
        );
        // Series assignment matches directly; issue/list assignments need an
        // unread issue, so a read-only tag cannot surface the series.
        assert!(clause.contains("ta.thread_id = t.id"));
        assert!(clause.contains("ti.status = 'unread'"));
        assert!(clause.contains("ta.issue_id = ti.id"));
        assert!(clause.contains("ta.custom_cbl_list_id = l.id"));
    }
}
