//! Queue collection SQL builder and provider cover projection (#6204, #3604).
//!
//! The Queue rows, their display ranks, filtered totals, series cover and the
//! per-series unmapped/missing-cover maintenance summary all derive from one
//! statement. A series qualifies for a maintenance filter when any owned issue
//! in its scope matches the issue-level predicate, so a mapped next-unread
//! issue never hides a read issue that still needs repair.

use super::cover::{confirmed_identity_exists, cover_url_expression, TYPED_COVER_JOIN};
use super::{tag_filter_predicate, QueueBrowseFilter, MAINTENANCE_ISSUE_LIMIT};

const THREADS_SQL_PREFIX: &str = r#"
WITH auth AS (
    SELECT u.id AS user_id,
           COALESCE(trunc(extract(epoch FROM u.password_changed_at))::bigint, 0) AS password_epoch,
           EXISTS(SELECT 1 FROM revoked_tokens r WHERE r.jti = $2) AS revoked
    FROM users u
    WHERE u.username = $1
    LIMIT 1
),
me AS (
    SELECT COALESCE($6::int, (SELECT user_id FROM auth WHERE NOT revoked AND password_epoch <= $3)) AS user_id
),
ranked AS (
    SELECT t.id,
           row_number() OVER (ORDER BY {blocked}, t.queue_position, t.id)::int AS display_position
    FROM threads t
    JOIN me ON t.user_id = me.user_id
    WHERE t.status = 'active'
      {queue_membership}
),
page AS (
    SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
           t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
           public.thread_manual_credits_json(t.id) AS manual_creator_credits,
           r.display_position,
           row_number() OVER (ORDER BY {order})::int AS page_ord,
           CASE WHEN t.total_issues IS NOT NULL
                THEN (SELECT count(*)::int FROM issues i
                      WHERE i.thread_id = t.id AND i.status = 'unread'
                        AND i.merged_into_issue_id IS NULL)
                ELSE t.issues_remaining END AS issues_remaining,
           (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
    FROM threads t
    JOIN me ON t.user_id = me.user_id
    JOIN ranked r ON r.id = t.id
    WHERE t.status = 'active'
      {title_search}
      {browse_filter}
      {tag_filter}
      {upcoming_filter}
      {cursor}
      {queue_membership}
    ORDER BY page_ord
    LIMIT $5
),
health AS (
    SELECT p.id AS thread_id,
           COALESCE(state.tracked_issue_count, 0)::int AS tracked_issue_count,
           COALESCE(state.confirmed_issue_count, 0)::int AS confirmed_issue_count,
           COALESCE(state.needs_mapping_count, 0)::int AS needs_mapping_count,
           COALESCE(state.needs_review_count, 0)::int AS needs_review_count,
           COALESCE(state.metadata_missing_count, 0)::int AS metadata_missing_count
    FROM page p
    LEFT JOIN (
        SELECT thread_state.thread_id,
               count(*)::int AS tracked_issue_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count > 0))::int
                   AS confirmed_issue_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count = 0))::int
                   AS needs_mapping_count,
               (count(*) FILTER (WHERE thread_state.confirmed_count > 1))::int
                   AS needs_review_count,
               (count(*) FILTER (WHERE thread_state.metadata_missing_count > 0))::int
                   AS metadata_missing_count
        FROM (
            -- confirmed_count uses the same any-provider confirmed-mapping
            -- definition as the maintenance projection's has_confirmed_identity
            -- (#6345/#6346), so the health indicator and the maintenance list
            -- can never disagree about whether an issue is mapped. Only the
            -- ComicVine identity feeds metadata_missing_count, because the
            -- roster fields it checks are ComicVine-shaped. The fields come
            -- from the typed row the import fills (#7878): an identity with
            -- no typed row, no issue number or no volume is missing metadata.
            SELECT i.id, i.thread_id,
                   count(m.issue_id) AS confirmed_count,
                   count(ei.id) FILTER (
                       WHERE cv.external_identity_id IS NULL
                          OR cv.issue_number IS NULL
                          OR cv.volume_comicvine_id IS NULL
                   ) AS metadata_missing_count
            FROM issues i
            LEFT JOIN issue_external_identity_mappings m
                   ON m.issue_id = i.id AND m.status = 'confirmed'
            LEFT JOIN external_identities ei
                   ON ei.id = m.external_identity_id AND ei.provider = 'comicvine'
            LEFT JOIN comicvine_issues cv ON cv.external_identity_id = ei.id
            WHERE i.thread_id IN (SELECT id FROM page WHERE total_issues IS NOT NULL)
              AND i.merged_into_issue_id IS NULL
            GROUP BY i.id, i.thread_id
        ) thread_state
        GROUP BY thread_state.thread_id
    ) state ON state.thread_id = p.id
    WHERE p.total_issues IS NOT NULL
),
-- One representative cover per page thread, computed set-based in one
-- statement. Each issue first takes the same mapping the issue card uses
-- (confirmed only, then confidence and identity id: `mapping_election`), so issue
-- actions and Queue never disagree. The thread then takes the next unread
-- issue's cover, falling back to the first covered issue by position.
-- Only ComicVine confirmed mappings expose covers, matching issue_service.rs.
issue_cover AS (
    SELECT DISTINCT ON (i.id)
           i.id AS issue_id, i.thread_id, i.position,
           {cover_url_expr} AS cover_url

    FROM page p
    JOIN issues i ON i.thread_id = p.id AND i.merged_into_issue_id IS NULL
    JOIN issue_external_identity_mappings m
        ON m.issue_id = i.id AND m.status = 'confirmed'
    JOIN external_identities ei
        ON ei.id = m.external_identity_id
       AND ei.entity_type = 'issue'
       AND ei.provider = 'comicvine'
    {typed_cover_join}
    ORDER BY i.id, {election}
),
-- Each issue reuses its `issue_cover` row, so the cover is computed once per
-- issue for both the series cover and the maintenance summary (#7878).
maintenance_issue AS (
    SELECT i.id AS issue_id, i.thread_id, i.position, i.issue_number,
           i.status AS issue_status,
           confirmed.has_confirmed_identity,
           ic.cover_url,
           row_number() OVER (
               PARTITION BY i.thread_id
               ORDER BY CASE WHEN {affected_rank_predicate} THEN 0 ELSE 1 END,
                        i.position, i.id
           ) AS issue_rank
    FROM page p
    JOIN issues i ON i.thread_id = p.id AND i.merged_into_issue_id IS NULL
    LEFT JOIN issue_cover ic ON ic.issue_id = i.id
    CROSS JOIN LATERAL (
        SELECT {confirmed_identity_exists} AS has_confirmed_identity
    ) confirmed
),
maintenance AS (
    SELECT mi.thread_id,
           count(*) FILTER (
               WHERE NOT mi.has_confirmed_identity
           )::int AS unmapped_issue_count,
           count(*) FILTER (
               WHERE mi.has_confirmed_identity AND mi.cover_url IS NULL
           )::int AS mapped_missing_cover_count,
           count(*) FILTER (
               WHERE mi.cover_url IS NULL
           )::int AS missing_cover_issue_count,
           count(*) FILTER (
               WHERE {maintenance_predicate}
           )::int AS affected_issue_count,
           COALESCE(json_agg(json_build_object(
               'issue_id', mi.issue_id,
               'issue_number', mi.issue_number,
               'status', mi.issue_status,
               'has_confirmed_identity', mi.has_confirmed_identity,
               'cover_image_url', mi.cover_url
           ) ORDER BY mi.position, mi.issue_id) FILTER (
               WHERE {maintenance_predicate} AND mi.issue_rank <= {maintenance_limit}
           ), '[]'::json) AS affected_issues
    FROM maintenance_issue mi
    GROUP BY mi.thread_id
),
series_cover AS (
    SELECT DISTINCT ON (ic.thread_id) ic.thread_id, ic.cover_url
    FROM issue_cover ic
    JOIN page p ON p.id = ic.thread_id
    WHERE ic.cover_url IS NOT NULL
    ORDER BY ic.thread_id,
             COALESCE(ic.issue_id = p.next_unread_issue_id, false) DESC,
             ic.position,
             ic.issue_id
)
SELECT json_build_object(
    'auth', (SELECT json_build_object(
        'password_epoch', password_epoch,
        'revoked', revoked
    ) FROM auth),
    'active_count', (SELECT count(*)::int FROM threads t
                     JOIN me ON t.user_id = me.user_id
                     WHERE t.status = 'active' AND t.queue_position >= 1),
    'filtered_count', (SELECT count(*)::int FROM threads t
                       JOIN me ON t.user_id = me.user_id
                       WHERE t.status = 'active' AND t.queue_position >= 1
                         {title_search}
                         {browse_filter}
                         {tag_filter}
                         {upcoming_filter}),
    'excluded_count', (SELECT count(*)::int FROM threads t
                       JOIN me ON t.user_id = me.user_id
                       WHERE t.status = 'excluded'),
    -- #6292: the authored list name lives on the single shared definition;
    -- the owned custom_cbl_lists row is only the caller's participation
    -- projection. The adoption join is one-to-one and stays set-based, with
    -- a local-name fallback for legacy lists that were never adopted.
    'list_names', COALESCE((
        SELECT json_agg(json_build_object(
                   'id', l.id, 'name', COALESCE(d.name, l.name)) ORDER BY l.id)
        FROM custom_cbl_lists l
        JOIN me ON l.user_id = me.user_id
        LEFT JOIN global_cbl_definition_adoptions a
               ON a.custom_cbl_list_id = l.id AND a.user_id = l.user_id
        LEFT JOIN global_cbl_definitions d ON d.id = a.definition_id
    ), '[]'::json),
    'rows', COALESCE((
        SELECT json_agg(json_build_object(
            'id', p.id,
            'title', p.title,
            'issues_remaining', p.issues_remaining,
            'queue_position', p.display_position,
            'stored_position', p.queue_position,
            'status', p.status,
            'last_activity_at', {activity_timestamp},
            'is_blocked', p.is_blocked,
            'total_issues', p.total_issues,
            'next_issue_number', p.next_issue_number,
            'series_cover_image_url', cov.cover_url,
            'notes', p.notes,
            'created_at', {created_timestamp},
            'manual_creator_credits', p.manual_creator_credits,
            'tags', COALESCE((
                SELECT json_agg(json_build_object(
                    'id', tg.id,
                    'name', tg.name,
                    'normalized_name', tg.normalized_name,
                    'scope', tg.scope,
                    'owner_user_id', tg.owner_user_id,
                    'color', tg.color,
                    'created_at', {tag_created_timestamp},
                    'updated_at', {tag_updated_timestamp}
                ) ORDER BY tg.scope DESC, tg.normalized_name)
                FROM tag_assignments_arc ta
                JOIN tags tg ON tg.id = ta.tag_id
                WHERE ta.thread_id = p.id
                  AND (tg.scope = 'global'
                       OR tg.owner_user_id = (SELECT user_id FROM me))
            ), '[]'::json),
            -- The typed volume columns the import fills (#7878), in the
            -- shape `series_metadata` reads. The archive JSON is not read.
            'series_documents', COALESCE((
                SELECT json_agg(json_build_object(
                    'name', cv.name,
                    'start_year', cv.start_year,
                    'publisher', cv.publisher_name
                ) ORDER BY m.confidence DESC NULLS LAST, cv.external_identity_id)
                FROM thread_external_series_mappings m
                JOIN comicvine_volumes cv ON cv.external_identity_id = m.external_identity_id
                WHERE m.thread_id = p.id AND m.status = 'confirmed'
            ), '[]'::json),
            'series_publication', (
                SELECT json_build_object(
                    'match_state', sp.match_state,
                    'provider_status', sp.provider_status,
                    'year_end', sp.year_end,
                    'next_issue_number', sp.next_issue_number,
                    'next_store_date', to_char(sp.next_store_date, 'YYYY-MM-DD'),
                    'next_foc_date', to_char(sp.next_foc_date, 'YYYY-MM-DD'),
                    'fallback_activity', sp.fallback_activity
                )
                FROM series_publication_status sp
                WHERE sp.thread_id = p.id
                ORDER BY sp.updated_at DESC, sp.id DESC
                LIMIT 1
            ),
            'health', (SELECT json_build_object(
                'tracked_issue_count', h.tracked_issue_count,
                'confirmed_issue_count', h.confirmed_issue_count,
                'needs_mapping_count', h.needs_mapping_count,
                'needs_review_count', h.needs_review_count,
                'metadata_missing_count', h.metadata_missing_count
            ) FROM health h WHERE h.thread_id = p.id),
            'maintenance', (SELECT json_build_object(
                'unmapped_issue_count', m.unmapped_issue_count,
                'mapped_missing_cover_count', m.mapped_missing_cover_count,
                'missing_cover_issue_count', m.missing_cover_issue_count,
                'affected_issue_count', m.affected_issue_count,
                'affected_issues', m.affected_issues,
                'affected_issue_limit_reached', m.affected_issue_count > {maintenance_limit}
            ) FROM maintenance m WHERE m.thread_id = p.id)
        ) ORDER BY p.page_ord)
        FROM page p
        LEFT JOIN series_cover cov ON cov.thread_id = p.id
    ), '[]'::json)
)::text
"#;

/// Queue-membership predicate shared by the list rows, their displayed
/// positions and the authoritative totals.
fn queue_membership_clause(status: &str) -> &'static str {
    if status == "active" {
        "AND t.queue_position >= 1"
    } else {
        ""
    }
}

/// Upcoming-release selection. The reading projection owns which threads have
/// a future unread issue, so this fragment only applies that exact id set and
/// never re-derives dates, exclusions or reading order in SQL. Every statement
/// still binds the parameter: outside the upcoming filter the empty array is a
/// no-op, keeping cursor placeholder positions stable.
fn upcoming_filter(browse: QueueBrowseFilter, param: &str) -> String {
    if browse == QueueBrowseFilter::Upcoming {
        format!("AND t.id = ANY({param}::int[])")
    } else {
        format!("AND (cardinality({param}::int[]) = 0 OR t.id = ANY({param}::int[]))")
    }
}

/// The three bound integer-array selections of one page statement. Every
/// statement binds all three; filters that do not use a set apply the empty
/// array as a no-op, which keeps the cursor placeholder positions stable.
#[derive(Debug, Clone, Copy)]
pub struct SetBinds<'a> {
    pub upcoming: &'a str,
    pub blocked: &'a str,
    pub tags: &'a str,
}

/// Assemble the page statement from its validated fragments.
///
/// Kept pure so the membership, ordering and maintenance-filter contract can be
/// regression-tested without a database connection. `#3604` requires the
/// rendered rows, the display ranks and both totals to derive from the same
/// queue predicate; `#6204` requires the row predicate, filtered count and
/// maintenance summary to derive from the same issue-level filter; `#8277`
/// requires the effective-tag row predicate and the filtered count to derive
/// from the same bounded tag selection.
pub fn build_threads_sql(
    status: &str,
    order: &str,
    cursor_sql: &str,
    blocked: &str,
    browse: QueueBrowseFilter,
    sets: SetBinds<'_>,
) -> String {
    THREADS_SQL_PREFIX
        .replace("t.status = 'active'", &format!("t.status = '{status}'"))
        .replace(
            &format!("WHERE t.status = '{status}' AND t.queue_position >= 1"),
            if status == "active" {
                "WHERE t.status = 'active' AND t.queue_position >= 1"
            } else {
                "WHERE FALSE"
            },
        )
        .replace("{order}", order)
        .replace("{cursor}", cursor_sql)
        .replace("{blocked}", blocked)
        .replace("{queue_membership}", queue_membership_clause(status))
        .replace("{browse_filter}", &browse.page_filter("$7", sets.blocked))
        .replace(
            "{tag_filter}",
            &tag_filter_predicate(sets.tags, "(SELECT user_id FROM me)"),
        )
        .replace(
            "{upcoming_filter}",
            &upcoming_filter(browse, sets.upcoming),
        )
        .replace("{maintenance_predicate}", &browse.predicate("mi"))
        .replace("{affected_rank_predicate}", &browse.source_predicate())
        .replace(
            "{confirmed_identity_exists}",
            &confirmed_identity_exists("i"),
        )
        .replace("{typed_cover_join}", TYPED_COVER_JOIN)
        .replace("{election}", &crate::mapping_election::order_by("m"))
        .replace("{maintenance_limit}", &MAINTENANCE_ISSUE_LIMIT.to_string())
        .replace("{cover_url_expr}", &cover_url_expression())
        .replace("{activity_timestamp}", &iso_timestamp("p.last_activity_at"))
        .replace("{created_timestamp}", &iso_timestamp("p.created_at"))
        .replace("{tag_created_timestamp}", &iso_timestamp("tg.created_at"))
        .replace("{tag_updated_timestamp}", &iso_timestamp("tg.updated_at"))
        .replace(
            "{title_search}",
            &crate::search_normalize::title_search_predicate("$4", "t.title"),
        )
}

fn iso_timestamp(column: &str) -> String {
    format!(
        "CASE WHEN {column} IS NULL THEN NULL \
         WHEN date_trunc('second', {column}) = {column} \
         THEN to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') \
         ELSE to_char({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active_sql(browse: QueueBrowseFilter) -> String {
        build_threads_sql(
            "active",
            "t.title, t.id",
            "",
            "false",
            browse,
            SetBinds {
                upcoming: "$8",
                blocked: "$9",
                tags: "$10",
            },
        )
    }

    #[test]
    fn missing_cover_filter_matches_unmapped_and_mapped_missing_art() {
        let sql = active_sql(QueueBrowseFilter::MissingCover);
        // The page and filtered count share the issue-level predicate. The
        // maintenance summary reads the same cover from `issue_cover` (#7878).
        assert_eq!(sql.matches("confirmed.cover_url IS NULL").count(), 2);
        assert!(sql.contains("ORDER BY CASE WHEN ic.cover_url IS NULL THEN 0"));
        assert!(sql.contains("'affected_issues', m.affected_issues"));
        assert!(sql.contains("mi.cover_url IS NULL"));
        assert!(!sql.contains("{browse_filter}"));
        assert!(!sql.contains("{cover_url_expr}"));
    }

    #[test]
    fn all_filter_keeps_membership_and_summary_counts_without_affected_rows() {
        let sql = active_sql(QueueBrowseFilter::All);
        assert!(!sql.contains("confirmed.cover_url IS NULL"));
        assert!(sql.contains("'unmapped_issue_count', m.unmapped_issue_count"));
        assert!(sql.contains("WHERE FALSE AND mi.issue_rank <= 50"));
    }

    #[test]
    fn unmapped_filter_uses_confirmed_identity_existence_not_thumbnail() {
        let sql = active_sql(QueueBrowseFilter::Unmapped);
        assert_eq!(
            sql.matches("NOT confirmed.has_confirmed_identity").count(),
            3
        );
        assert!(sql.contains("NOT mi.has_confirmed_identity"));
    }

    #[test]
    fn upcoming_filter_applies_the_projection_id_set_to_rows_and_count() {
        let sql = active_sql(QueueBrowseFilter::Upcoming);
        // Page rows and the authoritative filtered count share the exact set.
        assert_eq!(sql.matches("t.id = ANY($8::int[])").count(), 2);
        assert!(!sql.contains("cardinality($8::int[])"));
        // Upcoming is not a maintenance defect: no affected rows are invented.
        assert!(sql.contains("WHERE FALSE AND mi.issue_rank <= 50"));
        assert!(!sql.contains("{upcoming_filter}"));

        // Other filters still bind the parameter as a no-op, so cursor
        // placeholders after it never move.
        let all = active_sql(QueueBrowseFilter::All);
        assert_eq!(all.matches("cardinality($8::int[]) = 0").count(), 2);
    }

    #[test]
    fn tag_filter_predicate_shares_one_bound_between_rows_and_filtered_count() {
        let sql = active_sql(QueueBrowseFilter::All);
        // The page rows and the authoritative filtered count share the exact
        // effective-tag predicate (#8277), so counts describe every matching
        // queue entry, not the loaded page.
        assert_eq!(sql.matches("cardinality($10::int[]) = 0").count(), 2);
        assert_eq!(sql.matches("ta.tag_id = ANY($10::int[])").count(), 2);
        assert!(!sql.contains("{tag_filter}"));
        // The tag selection never changes the whole-queue active_count.
        assert!(sql.contains("'active_count', (SELECT count(*)::int FROM threads t"));
    }

    #[test]
    fn affected_rows_rank_matching_issues_before_the_projection_limit() {
        for (browse, source_predicate) in [
            (
                QueueBrowseFilter::Unmapped,
                "NOT confirmed.has_confirmed_identity",
            ),
            (QueueBrowseFilter::MissingCover, "ic.cover_url IS NULL"),
        ] {
            let sql = active_sql(browse);
            // The bound applies to matching issues, not to a series' whole
            // issue list, so a late affected issue is still returned (#6204).
            assert!(sql.contains(&format!(
                "ORDER BY CASE WHEN {source_predicate} THEN 0 ELSE 1 END"
            )));
            assert!(sql.contains("mi.issue_rank <= 50"));
            assert!(sql.contains("m.affected_issue_count > 50"));
            assert!(!sql.contains("{affected_rank_predicate}"));
            assert!(!sql.contains("{maintenance_limit}"));
        }
    }
}
