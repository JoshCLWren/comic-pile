-- Record which decision keys each source link's JSON document really carried
-- (#7650). The typed decision tables cannot represent the difference between a
-- NULL payload, an empty object/array, and a document that lacks one of the
-- optional keys (for example `created_artifacts` on rows written before #7343).
-- The read path uses these flags so it returns exactly the JSON the link held,
-- instead of padding missing keys or returning an empty document for NULL.
--
-- Additive only: CREATE TABLE plus a counted, idempotent INSERT ... SELECT.
-- Nothing is dropped, altered or deleted here; the JSON columns stay complete
-- and dual-written until the drop step (#7661).

CREATE TABLE IF NOT EXISTS public.cbl_source_link_decision_documents (
    link_id integer NOT NULL,
    has_selections boolean NOT NULL,
    selections_entry_decisions boolean NOT NULL,
    selections_series_decisions boolean NOT NULL,
    selections_series_overrides boolean NOT NULL,
    selections_adopted_issue_ids boolean NOT NULL,
    selections_created_artifacts boolean NOT NULL,
    created_artifacts_issue_ids boolean NOT NULL,
    created_artifacts_thread_ids boolean NOT NULL,
    has_overlap_decisions boolean NOT NULL,
    CONSTRAINT cbl_source_link_decision_documents_pkey
        PRIMARY KEY (link_id),
    CONSTRAINT cbl_source_link_decision_documents_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE
);

-- Refuse, before recording anything, the remaining shapes the pinned writer
-- cannot produce. The first migration could not refuse them: duplicate ids
-- and unknown nested keys would have been dropped by ON CONFLICT or ignored.
DO $$
DECLARE
    unknown_artifact_keys bigint;
    duplicate_adopted bigint;
    duplicate_created_issues bigint;
    duplicate_created_threads bigint;
    unknown_overlap_keys bigint;
BEGIN
    SELECT count(*) INTO unknown_artifact_keys
    FROM public.custom_cbl_source_links AS sl
    WHERE jsonb_typeof(sl.selections_json) = 'object'
      AND jsonb_typeof(sl.selections_json -> 'created_artifacts') = 'object'
      AND EXISTS (
          SELECT 1
          FROM jsonb_object_keys(sl.selections_json -> 'created_artifacts') AS entry(name)
          WHERE entry.name NOT IN ('issue_ids', 'thread_ids')
      );

    IF unknown_artifact_keys > 0 THEN
        RAISE EXCEPTION
            'source-link decision presence refused: % selections_json rows hold a created_artifacts key with no typed table; nothing was recorded',
            unknown_artifact_keys;
    END IF;

    SELECT count(*) INTO duplicate_adopted
    FROM (
        SELECT sl.id, element.value #>> '{}'
        FROM public.custom_cbl_source_links AS sl
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE WHEN jsonb_typeof(sl.selections_json -> 'adopted_issue_ids') = 'array'
                 THEN sl.selections_json -> 'adopted_issue_ids' ELSE '[]'::jsonb END
        ) AS element(value)
        GROUP BY 1, 2
        HAVING count(*) > 1
    ) AS duplicates;

    IF duplicate_adopted > 0 THEN
        RAISE EXCEPTION
            'source-link decision presence refused: % adopted_issue_ids elements repeat within one link; nothing was recorded',
            duplicate_adopted;
    END IF;

    SELECT count(*) INTO duplicate_created_issues
    FROM (
        SELECT sl.id, element.value #>> '{}'
        FROM public.custom_cbl_source_links AS sl
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE WHEN jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'issue_ids') = 'array'
                 THEN sl.selections_json -> 'created_artifacts' -> 'issue_ids' ELSE '[]'::jsonb END
        ) AS element(value)
        GROUP BY 1, 2
        HAVING count(*) > 1
    ) AS duplicates;

    IF duplicate_created_issues > 0 THEN
        RAISE EXCEPTION
            'source-link decision presence refused: % created_artifacts issue ids repeat within one link; nothing was recorded',
            duplicate_created_issues;
    END IF;

    SELECT count(*) INTO duplicate_created_threads
    FROM (
        SELECT sl.id, element.value #>> '{}'
        FROM public.custom_cbl_source_links AS sl
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE WHEN jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'thread_ids') = 'array'
                 THEN sl.selections_json -> 'created_artifacts' -> 'thread_ids' ELSE '[]'::jsonb END
        ) AS element(value)
        GROUP BY 1, 2
        HAVING count(*) > 1
    ) AS duplicates;

    IF duplicate_created_threads > 0 THEN
        RAISE EXCEPTION
            'source-link decision presence refused: % created_artifacts thread ids repeat within one link; nothing was recorded',
            duplicate_created_threads;
    END IF;

    SELECT count(*) INTO unknown_overlap_keys
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(sl.overlap_decisions_json) = 'array'
             THEN sl.overlap_decisions_json ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE jsonb_typeof(element.value) = 'object'
      AND EXISTS (
          SELECT 1
          FROM jsonb_object_keys(element.value) AS entry(name)
          WHERE entry.name NOT IN ('overlap_id', 'choice')
      );

    IF unknown_overlap_keys > 0 THEN
        RAISE EXCEPTION
            'source-link decision presence refused: % overlap_decisions elements hold a key with no typed column; nothing was recorded',
            unknown_overlap_keys;
    END IF;
END;
$$;

INSERT INTO public.cbl_source_link_decision_documents (
    link_id,
    has_selections,
    selections_entry_decisions,
    selections_series_decisions,
    selections_series_overrides,
    selections_adopted_issue_ids,
    selections_created_artifacts,
    created_artifacts_issue_ids,
    created_artifacts_thread_ids,
    has_overlap_decisions
)
SELECT
    sl.id,
    COALESCE(jsonb_typeof(sl.selections_json) = 'object', FALSE),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND (sl.selections_json ? 'entry_decisions'),
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND (sl.selections_json ? 'series_decisions'),
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND (sl.selections_json ? 'series_overrides'),
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND (sl.selections_json ? 'adopted_issue_ids'),
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND jsonb_typeof(sl.selections_json -> 'created_artifacts') = 'object',
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND jsonb_typeof(sl.selections_json -> 'created_artifacts') = 'object'
        AND ((sl.selections_json -> 'created_artifacts') ? 'issue_ids'),
        FALSE
    ),
    COALESCE(
        jsonb_typeof(sl.selections_json) = 'object'
        AND jsonb_typeof(sl.selections_json -> 'created_artifacts') = 'object'
        AND ((sl.selections_json -> 'created_artifacts') ? 'thread_ids'),
        FALSE
    ),
    COALESCE(jsonb_typeof(sl.overlap_decisions_json) = 'array', FALSE)
FROM public.custom_cbl_source_links AS sl
ON CONFLICT (link_id) DO NOTHING;

DO $$
DECLARE
    links bigint;
    documents bigint;
BEGIN
    SELECT count(*) INTO links FROM public.custom_cbl_source_links;
    SELECT count(*) INTO documents FROM public.cbl_source_link_decision_documents;
    RAISE NOTICE
        'source-link decision presence: % links; recorded document presence for % links',
        links, documents;
END;
$$;
