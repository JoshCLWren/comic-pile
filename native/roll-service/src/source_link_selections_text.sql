CASE WHEN sl.id IS NULL THEN NULL ELSE (
    SELECT jsonb_build_object(
        'entry_decisions', COALESCE((
            SELECT jsonb_object_agg(d.entry_key::text, d.decision)
            FROM public.cbl_source_link_entry_decisions d WHERE d.link_id = sl.id
        ), '{}'::jsonb),
        'series_decisions', COALESCE((
            SELECT jsonb_object_agg(d.series_key, d.decision)
            FROM public.cbl_source_link_series_decisions d WHERE d.link_id = sl.id
        ), '{}'::jsonb),
        'series_overrides', COALESCE((
            SELECT jsonb_object_agg(d.cbl_position::text, d.decision)
            FROM public.cbl_source_link_series_overrides d WHERE d.link_id = sl.id
        ), '{}'::jsonb),
        'adopted_issue_ids', COALESCE((
            SELECT jsonb_agg(d.issue_id ORDER BY d.ordinal)
            FROM public.cbl_source_link_adopted_issues d WHERE d.link_id = sl.id
        ), '[]'::jsonb),
        'created_artifacts', jsonb_build_object(
            'issue_ids', COALESCE((
                SELECT jsonb_agg(d.issue_id ORDER BY d.issue_id)
                FROM public.cbl_source_link_created_issues d WHERE d.link_id = sl.id
            ), '[]'::jsonb),
            'thread_ids', COALESCE((
                SELECT jsonb_agg(d.thread_id ORDER BY d.thread_id)
                FROM public.cbl_source_link_created_threads d WHERE d.link_id = sl.id
            ), '[]'::jsonb)
        )
    )::text
    )
END
