//! Shared oracle for #7652: rebuild a stored abandonment preview document
//! from the typed tables only. `mode`, `anchor_issue_id` and `scope_hash` come
//! from the operation row because the migration validates that the JSON
//! duplicates them exactly.

pub const TYPED_PREVIEW_SQL: &str = r#"
SELECT jsonb_build_object(
    'mode', o.mode,
    'anchor_issue_id', o.anchor_issue_id,
    'scope_hash', o.scope_hash,
    'series', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'thread_id', s.thread_id,
            'series_title', s.series_title,
            'scope', s.scope,
            'issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'issue'
            ), '[]'::jsonb),
            'excluded_issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'excluded'
            ), '[]'::jsonb),
            'protected_issue_ids', coalesce((
                SELECT jsonb_agg(i.issue_id ORDER BY i.position)
                FROM public.reading_abandonment_preview_series_issues AS i
                WHERE i.operation_id = s.operation_id
                  AND i.series_position = s.position AND i.kind = 'protected'
            ), '[]'::jsonb),
            'off_list_issue_count', s.off_list_issue_count,
            'list_entry_ids', coalesce((
                SELECT jsonb_agg(e.entry_id ORDER BY e.position)
                FROM public.reading_abandonment_preview_series_entries AS e
                WHERE e.operation_id = s.operation_id
                  AND e.series_position = s.position
            ), '[]'::jsonb),
            'shared_commitments', coalesce((
                SELECT jsonb_agg(jsonb_build_object(
                    'kind', c.kind, 'id', c.list_id,
                    'name', c.name, 'issue_count', c.issue_count
                ) ORDER BY c.position)
                FROM public.reading_abandonment_preview_series_commitments AS c
                WHERE c.operation_id = s.operation_id
                  AND c.series_position = s.position
            ), '[]'::jsonb),
            'protected', s.protected
        ) ORDER BY s.position)
        FROM public.reading_abandonment_preview_series AS s
        WHERE s.operation_id = o.id
    ), '[]'::jsonb),
    'affected_lists', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', a.list_id, 'name', a.name,
            'is_source', a.is_source, 'shared_issue_count', a.shared_issue_count
        ) ORDER BY a.position)
        FROM public.reading_abandonment_preview_affected_lists AS a
        WHERE a.operation_id = o.id
    ), '[]'::jsonb),
    'shared_commitments', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'kind', c.kind, 'id', c.list_id,
            'name', c.name, 'issue_count', c.issue_count
        ) ORDER BY c.position)
        FROM public.reading_abandonment_preview_commitments AS c
        WHERE c.operation_id = o.id
    ), '[]'::jsonb),
    'reachable_issue_ids', coalesce((
        SELECT jsonb_agg(r.issue_id ORDER BY r.position)
        FROM public.reading_abandonment_preview_reachable_issues AS r
        WHERE r.operation_id = o.id
    ), '[]'::jsonb),
    'discards_unstarted_adoption', p.discards_unstarted_adoption,
    'discard_generation', CASE
        WHEN p.discard_adoption_id IS NULL THEN 'null'::jsonb
        ELSE jsonb_build_object(
            'source_list_id', p.discard_source_list_id,
            'list_id', p.discard_list_id,
            'adoption_id', p.discard_adoption_id)
    END
)
FROM public.reading_abandonment_operations AS o
JOIN public.reading_abandonment_previews AS p ON p.operation_id = o.id
WHERE o.id = $1
"#;
