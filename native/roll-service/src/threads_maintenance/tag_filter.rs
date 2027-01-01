//! Queue tag filter selection for `GET /api/v2/threads` (#8277).
//!
//! The filter reuses the library search tag semantics: a comma-separated list
//! of tag ids whose values are OR-ed for inclusion. A queued series matches
//! when one selected tag is effective for its unread queue content: a
//! series-level assignment matches the series, while an issue-level
//! assignment (direct, or inherited through a reading-list entry) matches
//! only through an unread, unmerged issue. A tag attached only to a
//! previously read issue never matches unread queue content. Only tags
//! visible to the reader take part: global tags and the reader's own private
//! tags. Browsing never assigns tags or changes Roll eligibility.

use crate::ApiError;

/// Bound on one request's selected tag ids, matching the library search
/// filter bound so the two tag filter surfaces cannot drift (#8277).
pub const MAX_TAG_FILTER_VALUES: usize = 20;

/// Parse the `tags` query value into a bounded, de-duplicated tag-id list.
///
/// An absent or empty value selects no tags. A malformed id or an oversized
/// selection is rejected before any connection is checked out.
pub fn parse_tag_filter(raw: Option<&str>) -> Result<Vec<i32>, ApiError> {
    let mut ids: Vec<i32> = Vec::new();
    for value in raw.unwrap_or_default().split(',') {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let id: i32 = value
            .parse()
            .map_err(|_| ApiError::BadRequest(format!("Invalid tag id '{value}'")))?;
        // Tag ids come from a positive sequence; a non-positive id can never
        // name a visible tag, so reject it at the boundary instead of quietly
        // matching nothing.
        if id < 1 {
            return Err(ApiError::BadRequest(format!("Invalid tag id '{value}'")));
        }
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_TAG_FILTER_VALUES {
        return Err(ApiError::BadRequest(format!(
            "At most {MAX_TAG_FILTER_VALUES} tag filters are allowed"
        )));
    }
    Ok(ids)
}

/// The `{tag_filter}` statement fragment for one bound tag-id parameter.
///
/// Every statement binds the parameter, so an empty selection is a no-op and
/// the cursor placeholder positions stay stable. The row and the authoritative
/// filtered count share this one predicate, so counts describe every matching
/// queue entry rather than the loaded page. `me_expr` is the calling
/// statement's viewer expression; the tag visibility rule is the same one the
/// effective-tag inheritance and the row tag projection use.
pub fn tag_filter_predicate(param: &str, me_expr: &str) -> String {
    format!(
        "AND (cardinality({param}::int[]) = 0 OR EXISTS ( \
         SELECT 1 \
         FROM tag_assignments_arc ta \
         JOIN tags tg ON tg.id = ta.tag_id \
         WHERE ta.tag_id = ANY({param}::int[]) \
           AND (tg.scope = 'global' OR tg.owner_user_id = {me_expr}) \
           AND ( \
             ta.thread_id = t.id \
             OR EXISTS ( \
               SELECT 1 FROM issues i \
               WHERE i.id = ta.issue_id \
                 AND i.thread_id = t.id \
                 AND i.status = 'unread' \
                 AND i.merged_into_issue_id IS NULL) \
             OR EXISTS ( \
               SELECT 1 \
               FROM custom_cbl_entries e \
               JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = {me_expr} \
               JOIN issues i ON i.id = e.issue_id \
               WHERE e.list_id = ta.custom_cbl_list_id \
                 AND i.thread_id = t.id \
                 AND i.status = 'unread' \
                 AND i.merged_into_issue_id IS NULL))))"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_empty_selection_selects_no_tags() {
        assert!(parse_tag_filter(None).unwrap().is_empty());
        assert!(parse_tag_filter(Some("")).unwrap().is_empty());
        assert!(parse_tag_filter(Some("  ")).unwrap().is_empty());
        assert!(parse_tag_filter(Some(",,")).unwrap().is_empty());
    }

    #[test]
    fn selection_trims_splits_and_deduplicates() {
        assert_eq!(parse_tag_filter(Some("3, 1,3,2")).unwrap(), vec![3, 1, 2]);
    }

    #[test]
    fn malformed_and_oversized_selections_are_rejected_before_sql() {
        assert!(matches!(
            parse_tag_filter(Some("1,abc")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_tag_filter(Some("1;2")),
            Err(ApiError::BadRequest(_))
        ));
        // A non-positive id can never name a visible tag.
        for raw in ["0", "-1", "3,-2"] {
            assert!(
                matches!(parse_tag_filter(Some(raw)), Err(ApiError::BadRequest(_))),
                "{raw} must be rejected"
            );
        }
        let too_many = (1..=(MAX_TAG_FILTER_VALUES as i32 + 1))
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let error = parse_tag_filter(Some(&too_many)).unwrap_err();
        assert_eq!(
            error.detail(),
            "At most 20 tag filters are allowed",
            "{error:?}"
        );
        // Duplicates collapse before the bound, so a repeated id is harmless.
        let repeated = vec!["7"; MAX_TAG_FILTER_VALUES + 5].join(",");
        assert_eq!(parse_tag_filter(Some(&repeated)).unwrap(), vec![7]);
    }

    #[test]
    fn predicate_is_a_bound_no_op_with_shared_visibility_and_unread_scope() {
        let sql = tag_filter_predicate("$10", "(SELECT user_id FROM me)");
        // Rows and the authoritative filtered count bind one parameter.
        assert_eq!(sql.matches("cardinality($10::int[]) = 0").count(), 1);
        assert_eq!(sql.matches("ANY($10::int[])").count(), 1);
        // The library's effective-tag visibility rule, unchanged.
        assert!(sql.contains("tg.scope = 'global' OR tg.owner_user_id = (SELECT user_id FROM me)"));
        // Series-level assignments match the series ...
        assert!(sql.contains("ta.thread_id = t.id"));
        // ... while issue-level and reading-list inheritance match only
        // through unread, unmerged issues.
        assert_eq!(sql.matches("i.status = 'unread'").count(), 2);
        assert_eq!(sql.matches("i.merged_into_issue_id IS NULL").count(), 2);
        assert!(sql.contains("e.list_id = ta.custom_cbl_list_id"));
        // Reading-list inheritance requires the list to belong to the viewer,
        // matching the shared effective-tag logic.
        assert!(sql.contains(
            "JOIN custom_cbl_lists l ON l.id = e.list_id AND l.user_id = (SELECT user_id FROM me)"
        ));
    }
}
