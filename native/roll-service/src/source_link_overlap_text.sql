CASE WHEN sl.id IS NULL THEN NULL ELSE (
    SELECT COALESCE(
        jsonb_agg(
            jsonb_build_object('overlap_id', d.overlap_id, 'choice', d.choice)
            ORDER BY d.ordinal
        ),
        '[]'::jsonb
    )::text
    FROM public.cbl_source_link_overlap_decisions d WHERE d.link_id = sl.id
) END
