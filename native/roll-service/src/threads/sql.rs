//! SQL statement fragments shared by the owner-scoped thread collections.

/// Page-statement prefix shared by the active, completed, excluded and stale
/// collection reads. The active Queue keeps its queue-membership predicate,
/// while the completed/excluded status pages and the stale keyset page replace
/// the membership fragment per collection.
pub(super) const THREADS_SQL_PREFIX: &str = r#"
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
    WHERE t.status = '{status}'
      {ranked_membership}
),
page AS (
    SELECT t.id, t.next_unread_issue_id, t.title, t.queue_position, t.status,
           t.last_activity_at, t.is_blocked, t.total_issues, t.notes, t.created_at,
           t.manual_creator_credits,
           r.display_position,
           row_number() OVER (ORDER BY {order})::int AS page_ord,
           CASE WHEN t.total_issues IS NOT NULL
                THEN (SELECT count(*)::int FROM issues i
                      WHERE i.thread_id = t.id AND i.status = 'unread')
                ELSE t.issues_remaining END AS issues_remaining,
           (SELECT i.issue_number FROM issues i WHERE i.id = t.next_unread_issue_id) AS next_issue_number
    FROM threads t
    JOIN me ON t.user_id = me.user_id
    LEFT JOIN ranked r ON r.id = t.id
    WHERE t.status = '{status}'
      AND ($4 = '' OR t.title ILIKE '%' || $4 || '%')
      {cursor}
      {page_membership}
      {page_predicate}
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
            SELECT i.id, i.thread_id,
                   count(ei.id) AS confirmed_count,
                   count(ei.id) FILTER (
                       WHERE COALESCE(ei.metadata_json->>'issue_number', '') = ''
                          OR COALESCE(ei.metadata_json->'volume'->>'name',
                                      ei.metadata_json->>'volume_name', '') = ''
                   ) AS metadata_missing_count
            FROM issues i
            LEFT JOIN issue_external_identity_mappings m
                   ON m.issue_id = i.id AND m.status = 'confirmed'
            LEFT JOIN external_identities ei
                   ON ei.id = m.external_identity_id AND ei.provider = 'comicvine'
            WHERE i.thread_id IN (SELECT id FROM page WHERE total_issues IS NOT NULL)
            GROUP BY i.id, i.thread_id
        ) thread_state
        GROUP BY thread_state.thread_id
    ) state ON state.thread_id = p.id
    WHERE p.total_issues IS NOT NULL
),
-- One representative cover per page thread, computed set-based in one
-- statement. Each issue first takes the same mapping the issue card uses
-- (confirmed only, then confidence, updated_at and mapping id), so issue
-- actions and Queue never disagree. The thread then takes the next unread
-- issue's cover, falling back to the first covered issue by position.
-- Only ComicVine confirmed mappings expose covers, matching issue_service.rs.
issue_cover AS (
    SELECT DISTINCT ON (i.id)
           i.id AS issue_id, i.thread_id, i.position,
           {cover} AS cover_url
    FROM page p
    JOIN issues i ON i.thread_id = p.id
    JOIN issue_external_identity_mappings m
        ON m.issue_id = i.id AND m.status = 'confirmed'
    JOIN external_identities ei
        ON ei.id = m.external_identity_id
       AND ei.entity_type = 'issue'
       AND lower(ei.provider) IN ('comicvine', 'comic_vine')
    ORDER BY i.id, m.confidence DESC NULLS LAST, m.updated_at DESC, m.id DESC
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
                     WHERE {active_count_where}),
    'filtered_count', (SELECT count(*)::int FROM threads t
                       JOIN me ON t.user_id = me.user_id
                       WHERE {filtered_count_where}),
    'list_names', COALESCE((
        SELECT json_agg(json_build_object('id', l.id, 'name', l.name) ORDER BY l.id)
        FROM custom_cbl_lists l
        JOIN me ON l.user_id = me.user_id
    ), '[]'::json),
    'rows', COALESCE((
        SELECT json_agg(json_build_object(
            'id', p.id,
            'title', p.title,
            'issues_remaining', p.issues_remaining,
            'queue_position', {queue_position_expr},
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
                ) ORDER BY tg.scope DESC, tg.normalized_name, ta.target_type)
                FROM tag_assignments ta
                JOIN tags tg ON tg.id = ta.tag_id
                WHERE ta.target_type = 'Thread' AND ta.target_id = p.id
                  AND (tg.scope = 'global'
                       OR tg.owner_user_id = (SELECT user_id FROM me))
            ), '[]'::json),
            'series_documents', COALESCE((
                SELECT json_agg(ei.metadata_json ORDER BY m.confidence DESC NULLS LAST, ei.id)
                FROM thread_external_series_mappings m
                JOIN external_identities ei ON ei.id = m.external_identity_id
                WHERE m.thread_id = p.id AND m.status = 'confirmed'
            ), '[]'::json),
            'health', (SELECT json_build_object(
                'tracked_issue_count', h.tracked_issue_count,
                'confirmed_issue_count', h.confirmed_issue_count,
                'needs_mapping_count', h.needs_mapping_count,
                'needs_review_count', h.needs_review_count,
                'metadata_missing_count', h.metadata_missing_count
            ) FROM health h WHERE h.thread_id = p.id)
        ) ORDER BY p.page_ord)
        FROM page p
        LEFT JOIN series_cover cov ON cov.thread_id = p.id
    ), '[]'::json)
)::text
"#;
