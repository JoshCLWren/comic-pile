CASE WHEN sl.id IS NULL THEN NULL ELSE (
    SELECT CASE
        WHEN s.link_id IS NULL OR NOT s.has_selections THEN NULL
        ELSE
            CASE WHEN s.selections_entry_decisions THEN jsonb_build_object(
                'entry_decisions', COALESCE((
                    SELECT jsonb_object_agg(d.entry_key::text, d.decision)
                    FROM public.cbl_source_link_entry_decisions d WHERE d.link_id = sl.id
                ), '{}'::jsonb)
            ) ELSE '{}'::jsonb END ||
            CASE WHEN s.selections_series_decisions THEN jsonb_build_object(
                'series_decisions', COALESCE((
                    SELECT jsonb_object_agg(d.series_key, d.decision)
                    FROM public.cbl_source_link_series_decisions d WHERE d.link_id = sl.id
                ), '{}'::jsonb)
            ) ELSE '{}'::jsonb END ||
            CASE WHEN s.selections_series_overrides THEN jsonb_build_object(
                'series_overrides', COALESCE((
                    SELECT jsonb_object_agg(d.cbl_position::text, d.decision)
                    FROM public.cbl_source_link_series_overrides d WHERE d.link_id = sl.id
                ), '{}'::jsonb)
            ) ELSE '{}'::jsonb END ||
            CASE WHEN s.selections_adopted_issue_ids THEN jsonb_build_object(
                'adopted_issue_ids', COALESCE((
                    SELECT jsonb_agg(d.issue_id ORDER BY d.ordinal)
                    FROM public.cbl_source_link_adopted_issues d WHERE d.link_id = sl.id
                ), '[]'::jsonb)
            ) ELSE '{}'::jsonb END ||
            CASE WHEN s.selections_created_artifacts THEN jsonb_build_object(
                'created_artifacts',
                CASE WHEN s.created_artifacts_issue_ids THEN jsonb_build_object(
                    'issue_ids', COALESCE((
                        SELECT jsonb_agg(d.issue_id ORDER BY d.issue_id)
                        FROM public.cbl_source_link_created_issues d WHERE d.link_id = sl.id
                    ), '[]'::jsonb)
                ) ELSE '{}'::jsonb END ||
                CASE WHEN s.created_artifacts_thread_ids THEN jsonb_build_object(
                    'thread_ids', COALESCE((
                        SELECT jsonb_agg(d.thread_id ORDER BY d.thread_id)
                        FROM public.cbl_source_link_created_threads d WHERE d.link_id = sl.id
                    ), '[]'::jsonb)
                ) ELSE '{}'::jsonb END
            ) ELSE '{}'::jsonb END
    END
    FROM public.cbl_source_link_decision_documents s
    WHERE s.link_id = sl.id
)::text END
