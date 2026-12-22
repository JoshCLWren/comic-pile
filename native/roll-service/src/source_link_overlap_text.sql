CASE WHEN sl.id IS NULL THEN NULL ELSE (
    SELECT CASE
        WHEN s.link_id IS NULL OR NOT s.has_overlap_decisions THEN NULL
        ELSE COALESCE((
            SELECT jsonb_agg(
                jsonb_build_object('overlap_id', d.overlap_id, 'choice', d.choice)
                ORDER BY d.ordinal
            )
            FROM public.cbl_source_link_overlap_decisions d WHERE d.link_id = sl.id
        ), '[]'::jsonb)
    END
    FROM public.cbl_source_link_decision_documents s
    WHERE s.link_id = sl.id
)::text END
