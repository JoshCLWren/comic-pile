//! Set-based Roll tag-filter SQL fragments for the canonical eligibility snapshot.
//!
//! These CTEs are spliced into the owner-scoped Reading List snapshot so the
//! stored filter and the effective filter-tag hits for owned issues load in the
//! same statement as the rest of eligibility inputs. No second evaluator.

/// CTEs appended to [`crate::option_inputs::SNAPSHOT_CTES`].
///
/// Depends on `owned_issues` and `owned_threads` from the base snapshot and on
/// the `me` CTE for owner scoping. Returns at most one filter row and only
/// tag-hit rows for tag ids referenced by that filter.
pub(crate) const ROLL_TAG_FILTER_CTES: &str = r#",
roll_tag_filter_row AS (
    SELECT include_mode, include_tag_ids, exclude_tag_ids
    FROM roll_tag_filters
    WHERE user_id = (SELECT user_id FROM me)
),
roll_filter_tag_ids AS (
    SELECT DISTINCT tag_id
    FROM roll_tag_filter_row,
         LATERAL unnest(include_tag_ids || exclude_tag_ids) AS tag_id
),
visible_roll_filter_tag_ids AS (
    SELECT t.id AS tag_id
    FROM tags t
    JOIN roll_filter_tag_ids f ON f.tag_id = t.id
    WHERE t.scope = 'global' OR t.owner_user_id = (SELECT user_id FROM me)
),
roll_filter_issue_tag_hits AS (
    SELECT ta.target_id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_issues oi ON oi.id = ta.target_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Issue'
    UNION
    SELECT oi.id AS issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN owned_threads ot ON ot.id = ta.target_id
    JOIN owned_issues oi ON oi.thread_id = ot.id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'Thread'
    UNION
    SELECT rpi.issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN continuity_plans cp ON cp.id = ta.target_id AND cp.user_id = (SELECT user_id FROM me)
    JOIN reading_plan_issues rpi ON rpi.plan_id = cp.id
    JOIN owned_issues oi ON oi.id = rpi.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'ContinuityPlan'
    UNION
    SELECT e.issue_id, ta.tag_id
    FROM tag_assignments ta
    JOIN continuity_plans cp ON cp.id = ta.target_id AND cp.user_id = (SELECT user_id FROM me)
    JOIN reading_plan_sources s ON s.plan_id = cp.id AND s.custom_cbl_list_id IS NOT NULL
    JOIN custom_cbl_lists l ON l.id = s.custom_cbl_list_id AND l.user_id = cp.user_id
    JOIN custom_cbl_entries e ON e.list_id = l.id
    JOIN owned_issues oi ON oi.id = e.issue_id
    JOIN visible_roll_filter_tag_ids vf ON vf.tag_id = ta.tag_id
    WHERE ta.target_type = 'ContinuityPlan'
)"#;

/// JSON projection fields appended inside the snapshot object.
pub(crate) const ROLL_TAG_FILTER_PROJECTION: &str = r#",
        'roll_tag_filter', (SELECT to_jsonb(r) FROM (
            SELECT include_mode, include_tag_ids, exclude_tag_ids
            FROM roll_tag_filter_row
        ) r),
        'roll_filter_issue_tag_hits', COALESCE((SELECT jsonb_agg(to_jsonb(h))
            FROM (SELECT issue_id, tag_id FROM roll_filter_issue_tag_hits ORDER BY issue_id, tag_id) h), '[]'::jsonb)"#;
