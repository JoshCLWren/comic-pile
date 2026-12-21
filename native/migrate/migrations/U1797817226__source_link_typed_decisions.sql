-- Normalize custom_cbl_source_links adoption decisions into typed tables (#7650).
--
-- Additive step only (owner rule 2026-12-20): selections_json and
-- overlap_decisions_json stay complete and this migration never DROPs, ALTERs,
-- UPDATEs or DELETEs an existing row. The drop step is #7661. During the
-- transition the application dual-writes: it writes these rows and both old
-- JSON columns in the same transaction, and every read uses these rows only.
-- Rolling the app back is safe because the JSON columns remain complete.
--
-- Pinned source shape (writer at this head,
-- native/roll-service/src/issue_identity/commit_tx.rs):
--   selections_json = {
--     entry_decisions:   {<int32 entry key>: "include"|"exclude"},
--     series_decisions:  {<series key>:      "include"|"exclude"},
--     series_overrides:  {<int32 cbl position>: "include"|"exclude"},
--     adopted_issue_ids: [<int32 issues.id>],
--     created_artifacts: {issue_ids: [<int32 issues.id>],
--                         thread_ids: [<int32 threads.id>]}
--   }
--   overlap_decisions_json = [
--     {overlap_id: <text>, choice: "protect_order"|"continue_series"}
--   ]
--
-- Array order is part of the shape: the adopted set and the overlap answers are
-- restored in the order they were committed, so each list keeps an `ordinal`.
-- Every id is a real FK with an explicit ON DELETE, and every FK has an index
-- whose leading column is the FK column (#7590 ADR R2/R3).
--
-- Retention: every child row is owned by its source link (ON DELETE CASCADE),
-- and source links are deleted with their Reading List or reader, so no
-- separate purge path is needed.

CREATE TABLE IF NOT EXISTS public.cbl_source_link_overlap_decisions (
    link_id integer NOT NULL,
    ordinal integer NOT NULL,
    overlap_id text NOT NULL,
    choice text NOT NULL,
    CONSTRAINT cbl_source_link_overlap_decisions_pkey
        PRIMARY KEY (link_id, overlap_id),
    CONSTRAINT cbl_source_link_overlap_decisions_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_overlap_decisions_ordinal_key
        UNIQUE (link_id, ordinal),
    CONSTRAINT cbl_source_link_overlap_decisions_ordinal_check CHECK (ordinal >= 0),
    CONSTRAINT cbl_source_link_overlap_decisions_choice_check CHECK (
        choice IN ('protect_order', 'continue_series')
    )
);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_series_decisions (
    link_id integer NOT NULL,
    series_key text NOT NULL,
    decision text NOT NULL,
    CONSTRAINT cbl_source_link_series_decisions_pkey
        PRIMARY KEY (link_id, series_key),
    CONSTRAINT cbl_source_link_series_decisions_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_series_decisions_decision_check CHECK (
        decision IN ('include', 'exclude')
    )
);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_series_overrides (
    link_id integer NOT NULL,
    cbl_position integer NOT NULL,
    decision text NOT NULL,
    CONSTRAINT cbl_source_link_series_overrides_pkey
        PRIMARY KEY (link_id, cbl_position),
    CONSTRAINT cbl_source_link_series_overrides_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_series_overrides_decision_check CHECK (
        decision IN ('include', 'exclude')
    )
);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_entry_decisions (
    link_id integer NOT NULL,
    entry_key integer NOT NULL,
    decision text NOT NULL,
    CONSTRAINT cbl_source_link_entry_decisions_pkey
        PRIMARY KEY (link_id, entry_key),
    CONSTRAINT cbl_source_link_entry_decisions_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_entry_decisions_decision_check CHECK (
        decision IN ('include', 'exclude')
    )
);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_adopted_issues (
    link_id integer NOT NULL,
    ordinal integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT cbl_source_link_adopted_issues_pkey
        PRIMARY KEY (link_id, issue_id),
    CONSTRAINT cbl_source_link_adopted_issues_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_adopted_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_adopted_issues_ordinal_key
        UNIQUE (link_id, ordinal),
    CONSTRAINT cbl_source_link_adopted_issues_ordinal_check CHECK (ordinal >= 0)
);

CREATE INDEX IF NOT EXISTS ix_cbl_source_link_adopted_issues_issue_id
    ON public.cbl_source_link_adopted_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_created_issues (
    link_id integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT cbl_source_link_created_issues_pkey
        PRIMARY KEY (link_id, issue_id),
    CONSTRAINT cbl_source_link_created_issues_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_created_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_cbl_source_link_created_issues_issue_id
    ON public.cbl_source_link_created_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.cbl_source_link_created_threads (
    link_id integer NOT NULL,
    thread_id integer NOT NULL,
    CONSTRAINT cbl_source_link_created_threads_pkey
        PRIMARY KEY (link_id, thread_id),
    CONSTRAINT cbl_source_link_created_threads_link_id_fkey
        FOREIGN KEY (link_id) REFERENCES public.custom_cbl_source_links(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_source_link_created_threads_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_cbl_source_link_created_threads_thread_id
    ON public.cbl_source_link_created_threads USING btree (thread_id);

-- Refuse, before copying anything, any row the pinned shape cannot hold. The
-- messages name the count so the deploy log reports what would be lost.
DO $$
DECLARE
    invalid_selections bigint;
    invalid_decision_values bigint;
    invalid_decision_keys bigint;
    invalid_adopted_elements bigint;
    orphan_adopted bigint;
    invalid_artifact_lists bigint;
    invalid_artifact_elements bigint;
    orphan_artifacts bigint;
    invalid_overlap bigint;
    invalid_overlap_elements bigint;
    duplicate_overlaps bigint;
BEGIN
    -- A JSON null payload carries nothing to copy, exactly like SQL NULL.
    SELECT count(*) INTO invalid_selections
    FROM public.custom_cbl_source_links AS sl
    WHERE sl.selections_json IS NOT NULL
      AND jsonb_typeof(sl.selections_json) <> 'null'
      AND (
           jsonb_typeof(sl.selections_json) <> 'object'
        OR COALESCE(jsonb_typeof(sl.selections_json -> 'entry_decisions'), 'object')
            NOT IN ('object', 'null')
        OR COALESCE(jsonb_typeof(sl.selections_json -> 'series_decisions'), 'object')
            NOT IN ('object', 'null')
        OR COALESCE(jsonb_typeof(sl.selections_json -> 'series_overrides'), 'object')
            NOT IN ('object', 'null')
        OR COALESCE(jsonb_typeof(sl.selections_json -> 'adopted_issue_ids'), 'array')
            NOT IN ('array', 'null')
        OR COALESCE(jsonb_typeof(sl.selections_json -> 'created_artifacts'), 'object')
            NOT IN ('object', 'null')
        OR COALESCE(
               jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'issue_ids'),
               'array'
           ) NOT IN ('array', 'null')
        OR COALESCE(
               jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'thread_ids'),
               'array'
           ) NOT IN ('array', 'null')
      );

    IF invalid_selections > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % custom_cbl_source_links rows have an unexpected selections_json shape; nothing was copied',
            invalid_selections;
    END IF;

    -- Every key the writer emits has a typed home; an unknown key would be
    -- silently lost, so refuse it instead.
    SELECT count(*) INTO invalid_selections
    FROM public.custom_cbl_source_links AS sl
    WHERE jsonb_typeof(sl.selections_json) = 'object'
      AND EXISTS (
          SELECT 1
          FROM jsonb_object_keys(sl.selections_json) AS entry(name)
          WHERE entry.name NOT IN (
              'entry_decisions', 'series_decisions', 'series_overrides',
              'adopted_issue_ids', 'created_artifacts'
          )
      );

    IF invalid_selections > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % selections_json rows hold a key with no typed table; nothing was copied',
            invalid_selections;
    END IF;

    SELECT count(*) INTO invalid_decision_values
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL (VALUES
        (sl.selections_json -> 'entry_decisions'),
        (sl.selections_json -> 'series_decisions'),
        (sl.selections_json -> 'series_overrides')
    ) AS decisions(payload)
    CROSS JOIN LATERAL jsonb_each_text(
        CASE WHEN jsonb_typeof(decisions.payload) = 'object'
             THEN decisions.payload ELSE '{}'::jsonb END
    ) AS item(key, value)
    WHERE item.value NOT IN ('include', 'exclude');

    IF invalid_decision_values > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % decision values are not include/exclude; nothing was copied',
            invalid_decision_values;
    END IF;

    -- entry_decisions and series_overrides are keyed by int32 in the writer.
    SELECT count(*) INTO invalid_decision_keys
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL (VALUES
        (sl.selections_json -> 'entry_decisions'),
        (sl.selections_json -> 'series_overrides')
    ) AS decisions(payload)
    CROSS JOIN LATERAL jsonb_each_text(
        CASE WHEN jsonb_typeof(decisions.payload) = 'object'
             THEN decisions.payload ELSE '{}'::jsonb END
    ) AS item(key, value)
    WHERE CASE WHEN item.key ~ '^-?[0-9]+$'
               THEN item.key::bigint NOT BETWEEN -2147483648 AND 2147483647
                    OR item.key::bigint::text <> item.key
               ELSE TRUE END;

    IF invalid_decision_keys > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % decision keys are not int32; nothing was copied',
            invalid_decision_keys;
    END IF;

    SELECT count(*) INTO invalid_adopted_elements
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(sl.selections_json -> 'adopted_issue_ids') = 'array'
             THEN sl.selections_json -> 'adopted_issue_ids' ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE jsonb_typeof(element.value) IS DISTINCT FROM 'number'
       OR CASE WHEN (element.value #>> '{}') ~ '^-?[0-9]+$'
               THEN (element.value #>> '{}')::bigint NOT BETWEEN -2147483648 AND 2147483647
               ELSE TRUE END;

    IF invalid_adopted_elements > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % adopted_issue_ids elements are not int32; nothing was copied',
            invalid_adopted_elements;
    END IF;

    SELECT count(*) INTO orphan_adopted
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(sl.selections_json -> 'adopted_issue_ids') = 'array'
             THEN sl.selections_json -> 'adopted_issue_ids' ELSE '[]'::jsonb END
    ) AS element(value)
    LEFT JOIN public.issues AS i ON i.id = (element.value #>> '{}')::integer
    WHERE i.id IS NULL;

    IF orphan_adopted > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % adopted_issue_ids elements name no issues row; nothing was copied',
            orphan_adopted;
    END IF;

    SELECT count(*) INTO invalid_artifact_lists
    FROM public.custom_cbl_source_links AS sl
    WHERE jsonb_typeof(sl.selections_json) = 'object'
      AND sl.selections_json -> 'created_artifacts' IS NOT NULL
      AND jsonb_typeof(sl.selections_json -> 'created_artifacts') = 'object'
      AND (
           (
               sl.selections_json -> 'created_artifacts' -> 'issue_ids' IS NOT NULL
               AND jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'issue_ids')
                   NOT IN ('array', 'null')
           )
        OR (
               sl.selections_json -> 'created_artifacts' -> 'thread_ids' IS NOT NULL
               AND jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'thread_ids')
                   NOT IN ('array', 'null')
           )
      );

    IF invalid_artifact_lists > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % created_artifacts id lists are not arrays; nothing was copied',
            invalid_artifact_lists;
    END IF;

    SELECT count(*) INTO invalid_artifact_elements
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL (VALUES
        (sl.selections_json -> 'created_artifacts' -> 'issue_ids'),
        (sl.selections_json -> 'created_artifacts' -> 'thread_ids')
    ) AS lists(payload)
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE jsonb_typeof(element.value) IS DISTINCT FROM 'number'
       OR CASE WHEN (element.value #>> '{}') ~ '^-?[0-9]+$'
               THEN (element.value #>> '{}')::bigint NOT BETWEEN -2147483648 AND 2147483647
               ELSE TRUE END;

    IF invalid_artifact_elements > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % created_artifacts elements are not int32; nothing was copied',
            invalid_artifact_elements;
    END IF;

    SELECT count(*) INTO orphan_artifacts
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL (VALUES
        ('issue', sl.selections_json -> 'created_artifacts' -> 'issue_ids'),
        ('thread', sl.selections_json -> 'created_artifacts' -> 'thread_ids')
    ) AS lists(kind, payload)
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE (
        lists.kind = 'issue'
        AND NOT EXISTS (
            SELECT 1 FROM public.issues AS i WHERE i.id = (element.value #>> '{}')::integer
        )
    ) OR (
        lists.kind = 'thread'
        AND NOT EXISTS (
            SELECT 1 FROM public.threads AS t WHERE t.id = (element.value #>> '{}')::integer
        )
    );

    IF orphan_artifacts > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % created_artifacts elements name no issues/threads row; nothing was copied',
            orphan_artifacts;
    END IF;

    SELECT count(*) INTO invalid_overlap
    FROM public.custom_cbl_source_links AS sl
    WHERE sl.overlap_decisions_json IS NOT NULL
      AND jsonb_typeof(sl.overlap_decisions_json) NOT IN ('array', 'null');

    IF invalid_overlap > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % overlap_decisions_json rows are not arrays; nothing was copied',
            invalid_overlap;
    END IF;

    SELECT count(*) INTO invalid_overlap_elements
    FROM public.custom_cbl_source_links AS sl
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(sl.overlap_decisions_json) = 'array'
             THEN sl.overlap_decisions_json ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE jsonb_typeof(element.value) IS DISTINCT FROM 'object'
       OR jsonb_typeof(element.value -> 'overlap_id') IS DISTINCT FROM 'string'
       OR jsonb_typeof(element.value -> 'choice') IS DISTINCT FROM 'string'
       OR COALESCE(element.value ->> 'choice', '') NOT IN ('protect_order', 'continue_series');

    IF invalid_overlap_elements > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % overlap_decisions elements do not match the pinned {overlap_id, choice} shape; nothing was copied',
            invalid_overlap_elements;
    END IF;

    SELECT count(*) INTO duplicate_overlaps
    FROM (
        SELECT sl.id, element.value ->> 'overlap_id'
        FROM public.custom_cbl_source_links AS sl
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE WHEN jsonb_typeof(sl.overlap_decisions_json) = 'array'
                 THEN sl.overlap_decisions_json ELSE '[]'::jsonb END
        ) AS element(value)
        GROUP BY 1, 2
        HAVING count(*) > 1
    ) AS duplicates;

    IF duplicate_overlaps > 0 THEN
        RAISE EXCEPTION
            'source-link decision normalization refused: % overlap ids were answered more than once per link; nothing was copied',
            duplicate_overlaps;
    END IF;
END;
$$;

-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING, so a replay
-- copies nothing twice and each list keeps its JSON order in `ordinal`.
INSERT INTO public.cbl_source_link_series_decisions (link_id, series_key, decision)
SELECT sl.id, item.key, item.value
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_each_text(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'series_decisions') = 'object'
         THEN sl.selections_json -> 'series_decisions' ELSE '{}'::jsonb END
) AS item(key, value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_series_overrides (link_id, cbl_position, decision)
SELECT sl.id, item.key::integer, item.value
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_each_text(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'series_overrides') = 'object'
         THEN sl.selections_json -> 'series_overrides' ELSE '{}'::jsonb END
) AS item(key, value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_entry_decisions (link_id, entry_key, decision)
SELECT sl.id, item.key::integer, item.value
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_each_text(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'entry_decisions') = 'object'
         THEN sl.selections_json -> 'entry_decisions' ELSE '{}'::jsonb END
) AS item(key, value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_adopted_issues (link_id, ordinal, issue_id)
SELECT sl.id, (element.ordinality - 1)::integer, (element.value #>> '{}')::integer
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'adopted_issue_ids') = 'array'
         THEN sl.selections_json -> 'adopted_issue_ids' ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_created_issues (link_id, issue_id)
SELECT sl.id, (element.value #>> '{}')::integer
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'issue_ids') = 'array'
         THEN sl.selections_json -> 'created_artifacts' -> 'issue_ids' ELSE '[]'::jsonb END
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_created_threads (link_id, thread_id)
SELECT sl.id, (element.value #>> '{}')::integer
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(sl.selections_json -> 'created_artifacts' -> 'thread_ids') = 'array'
         THEN sl.selections_json -> 'created_artifacts' -> 'thread_ids' ELSE '[]'::jsonb END
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_source_link_overlap_decisions (link_id, ordinal, overlap_id, choice)
SELECT sl.id, (element.ordinality - 1)::integer,
       element.value ->> 'overlap_id', element.value ->> 'choice'
FROM public.custom_cbl_source_links AS sl
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(sl.overlap_decisions_json) = 'array'
         THEN sl.overlap_decisions_json ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
ON CONFLICT DO NOTHING;

-- The deploy log carries what was copied (and, on a replay, the same totals).
DO $$
DECLARE
    links bigint;
    overlap_rows bigint;
    series_rows bigint;
    override_rows bigint;
    entry_rows bigint;
    adopted_rows bigint;
    created_issue_rows bigint;
    created_thread_rows bigint;
BEGIN
    SELECT count(*) INTO links FROM public.custom_cbl_source_links;
    SELECT count(*) INTO overlap_rows FROM public.cbl_source_link_overlap_decisions;
    SELECT count(*) INTO series_rows FROM public.cbl_source_link_series_decisions;
    SELECT count(*) INTO override_rows FROM public.cbl_source_link_series_overrides;
    SELECT count(*) INTO entry_rows FROM public.cbl_source_link_entry_decisions;
    SELECT count(*) INTO adopted_rows FROM public.cbl_source_link_adopted_issues;
    SELECT count(*) INTO created_issue_rows FROM public.cbl_source_link_created_issues;
    SELECT count(*) INTO created_thread_rows FROM public.cbl_source_link_created_threads;
    RAISE NOTICE
        'source-link decision normalization: % links; copied totals overlapping=%, series=%, overrides=%, entries=%, adopted=%, created_issues=%, created_threads=%',
        links, overlap_rows, series_rows, override_rows, entry_rows, adopted_rows,
        created_issue_rows, created_thread_rows;
END;
$$;
