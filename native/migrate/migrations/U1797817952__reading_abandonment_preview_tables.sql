-- Normalize reading_abandonment_operations.preview into typed child tables
-- (#7652). The table is empty on production, so this changes the shape before
-- rows arrive; the copy below is exact and re-runnable anyway.
--
-- Additive step only (owner rule 2026-12-20): the JSON column stays and this
-- migration never DROPs, ALTERs or UPDATEs an existing row. The drop step is
-- #7662. During the transition the application dual-writes: one transaction
-- writes these rows and the old JSON column, and reads use these rows.
--
-- Pinned source shape (writer at this head:
-- native/roll-service/src/reading_abandonment/store/mod.rs:158-175 serializes
-- scope::ComputedScope with serde_json::to_value; types in scope/mod.rs:56-117):
--   mode, anchor_issue_id?, scope_hash,
--   series[] {thread_id, series_title, scope, issue_ids[],
--             excluded_issue_ids[], protected_issue_ids[],
--             off_list_issue_count, list_entry_ids[],
--             shared_commitments[] {kind, id, name, issue_count}, protected},
--   affected_lists[] {id, name, is_source, shared_issue_count},
--   shared_commitments[] {kind, id, name, issue_count},
--   reachable_issue_ids[],
--   discards_unstarted_adoption,
--   discard_generation? {source_list_id, list_id, adoption_id}
-- mode/anchor_issue_id/scope_hash duplicate operation columns; they are
-- validated equal (never copied twice). `kind` is 'reading_list' at this head,
-- so each commitment `id` is a custom_cbl_lists id.
--
-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING after the
-- marker below, so a replay copies nothing twice. Every JSON array keeps its
-- order in `position`. Rows that do not fit the pinned shape are counted and
-- refused by the DO block before anything is copied.
--
-- Retention: every child is owned by its operation (ON DELETE CASCADE) and
-- operations are deleted with their reader/list, so there is no separate
-- purge path.

CREATE TABLE public.reading_abandonment_previews (
    operation_id integer NOT NULL,
    discards_unstarted_adoption boolean NOT NULL,
    discard_source_list_id integer,
    discard_list_id integer,
    discard_adoption_id integer,
    CONSTRAINT reading_abandonment_previews_pkey PRIMARY KEY (operation_id),
    CONSTRAINT reading_abandonment_previews_operation_id_fkey
        FOREIGN KEY (operation_id)
        REFERENCES public.reading_abandonment_operations(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_previews_discard_source_list_id_fkey
        FOREIGN KEY (discard_source_list_id)
        REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_previews_discard_list_id_fkey
        FOREIGN KEY (discard_list_id)
        REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_previews_discard_adoption_id_fkey
        FOREIGN KEY (discard_adoption_id)
        REFERENCES public.global_cbl_definition_adoptions(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_previews_discard_shape_check CHECK (
        num_nonnulls(discard_source_list_id, discard_list_id, discard_adoption_id)
            IN (0, 3)
    ),
    CONSTRAINT reading_abandonment_previews_discard_flag_check CHECK (
        discards_unstarted_adoption = (discard_adoption_id IS NOT NULL)
    )
);

-- R3 (#7590): every FK has an index whose leading column is the FK column.
CREATE INDEX ix_reading_abandonment_previews_discard_source_list_id
    ON public.reading_abandonment_previews USING btree (discard_source_list_id)
    WHERE discard_source_list_id IS NOT NULL;
CREATE INDEX ix_reading_abandonment_previews_discard_list_id
    ON public.reading_abandonment_previews USING btree (discard_list_id)
    WHERE discard_list_id IS NOT NULL;
CREATE INDEX ix_reading_abandonment_previews_discard_adoption_id
    ON public.reading_abandonment_previews USING btree (discard_adoption_id)
    WHERE discard_adoption_id IS NOT NULL;

CREATE TABLE public.reading_abandonment_preview_series (
    operation_id integer NOT NULL,
    position integer NOT NULL,
    thread_id integer NOT NULL,
    series_title text NOT NULL,
    scope text NOT NULL,
    off_list_issue_count integer NOT NULL,
    protected boolean NOT NULL,
    CONSTRAINT reading_abandonment_preview_series_pkey
        PRIMARY KEY (operation_id, position),
    CONSTRAINT reading_abandonment_preview_series_operation_id_fkey
        FOREIGN KEY (operation_id)
        REFERENCES public.reading_abandonment_previews(operation_id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_scope_check CHECK (
        scope IN ('series', 'issue')
    ),
    CONSTRAINT reading_abandonment_preview_series_position_check CHECK (position >= 0),
    CONSTRAINT reading_abandonment_preview_series_off_list_count_check CHECK (
        off_list_issue_count >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_series_thread_id
    ON public.reading_abandonment_preview_series USING btree (thread_id);

CREATE TABLE public.reading_abandonment_preview_series_issues (
    operation_id integer NOT NULL,
    series_position integer NOT NULL,
    kind text NOT NULL,
    position integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_series_issues_pkey
        PRIMARY KEY (operation_id, series_position, kind, position),
    CONSTRAINT reading_abandonment_preview_series_issues_series_fkey
        FOREIGN KEY (operation_id, series_position)
        REFERENCES public.reading_abandonment_preview_series(operation_id, position)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_issues_kind_check CHECK (
        kind IN ('issue', 'excluded', 'protected')
    ),
    CONSTRAINT reading_abandonment_preview_series_issues_position_check CHECK (
        position >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_series_issues_issue_id
    ON public.reading_abandonment_preview_series_issues USING btree (issue_id);

CREATE TABLE public.reading_abandonment_preview_series_entries (
    operation_id integer NOT NULL,
    series_position integer NOT NULL,
    position integer NOT NULL,
    entry_id integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_series_entries_pkey
        PRIMARY KEY (operation_id, series_position, position),
    CONSTRAINT reading_abandonment_preview_series_entries_series_fkey
        FOREIGN KEY (operation_id, series_position)
        REFERENCES public.reading_abandonment_preview_series(operation_id, position)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_entries_entry_id_fkey
        FOREIGN KEY (entry_id) REFERENCES public.custom_cbl_entries(id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_entries_position_check CHECK (
        position >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_series_entries_entry_id
    ON public.reading_abandonment_preview_series_entries USING btree (entry_id);

CREATE TABLE public.reading_abandonment_preview_series_commitments (
    operation_id integer NOT NULL,
    series_position integer NOT NULL,
    position integer NOT NULL,
    kind text NOT NULL,
    list_id integer NOT NULL,
    name text NOT NULL,
    issue_count integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_series_commitments_pkey
        PRIMARY KEY (operation_id, series_position, position),
    CONSTRAINT reading_abandonment_preview_series_commitments_series_fkey
        FOREIGN KEY (operation_id, series_position)
        REFERENCES public.reading_abandonment_preview_series(operation_id, position)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_commitments_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_series_commitments_kind_check CHECK (
        kind = 'reading_list'
    ),
    CONSTRAINT reading_abandonment_preview_series_commitments_position_check CHECK (
        position >= 0
    ),
    CONSTRAINT reading_abandonment_preview_series_commitments_issue_count_check CHECK (
        issue_count >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_series_commitments_list_id
    ON public.reading_abandonment_preview_series_commitments USING btree (list_id);

CREATE TABLE public.reading_abandonment_preview_commitments (
    operation_id integer NOT NULL,
    position integer NOT NULL,
    kind text NOT NULL,
    list_id integer NOT NULL,
    name text NOT NULL,
    issue_count integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_commitments_pkey
        PRIMARY KEY (operation_id, position),
    CONSTRAINT reading_abandonment_preview_commitments_operation_id_fkey
        FOREIGN KEY (operation_id)
        REFERENCES public.reading_abandonment_previews(operation_id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_commitments_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_commitments_kind_check CHECK (
        kind = 'reading_list'
    ),
    CONSTRAINT reading_abandonment_preview_commitments_position_check CHECK (
        position >= 0
    ),
    CONSTRAINT reading_abandonment_preview_commitments_issue_count_check CHECK (
        issue_count >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_commitments_list_id
    ON public.reading_abandonment_preview_commitments USING btree (list_id);

CREATE TABLE public.reading_abandonment_preview_affected_lists (
    operation_id integer NOT NULL,
    position integer NOT NULL,
    list_id integer NOT NULL,
    name text NOT NULL,
    is_source boolean NOT NULL,
    shared_issue_count integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_affected_lists_pkey
        PRIMARY KEY (operation_id, position),
    CONSTRAINT reading_abandonment_preview_affected_lists_operation_id_fkey
        FOREIGN KEY (operation_id)
        REFERENCES public.reading_abandonment_previews(operation_id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_affected_lists_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_affected_lists_position_check CHECK (
        position >= 0
    ),
    CONSTRAINT reading_abandonment_preview_affected_lists_shared_count_check CHECK (
        shared_issue_count >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_affected_lists_list_id
    ON public.reading_abandonment_preview_affected_lists USING btree (list_id);

CREATE TABLE public.reading_abandonment_preview_reachable_issues (
    operation_id integer NOT NULL,
    position integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT reading_abandonment_preview_reachable_issues_pkey
        PRIMARY KEY (operation_id, position),
    CONSTRAINT reading_abandonment_preview_reachable_issues_operation_id_fkey
        FOREIGN KEY (operation_id)
        REFERENCES public.reading_abandonment_previews(operation_id)
        ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_reachable_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE,
    CONSTRAINT reading_abandonment_preview_reachable_issues_position_check CHECK (
        position >= 0
    )
);

CREATE INDEX ix_reading_abandonment_preview_reachable_issues_issue_id
    ON public.reading_abandonment_preview_reachable_issues USING btree (issue_id);

-- Refuse, before copying anything, any row the pinned shape cannot hold. The
-- messages name the count so the deploy log reports what would be lost. The
-- casts in later checks are safe because an earlier check RAISEs first.
DO $$
DECLARE
    invalid_documents bigint;
    invalid_scalars bigint;
    mismatched_operations bigint;
    invalid_arrays bigint;
    invalid_series_elements bigint;
    invalid_issue_elements bigint;
    invalid_entry_elements bigint;
    invalid_commitment_elements bigint;
    invalid_affected_list_elements bigint;
    invalid_reachable_elements bigint;
    orphan_threads bigint;
    orphan_issues bigint;
    orphan_entries bigint;
    orphan_lists bigint;
    orphan_discard_targets bigint;
BEGIN
    SELECT count(*) INTO invalid_documents
    FROM public.reading_abandonment_operations AS o
    WHERE json_typeof(o.preview) IS DISTINCT FROM 'object';

    IF invalid_documents > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % operations hold a non-object preview; nothing was copied',
            invalid_documents;
    END IF;

    SELECT count(*) INTO invalid_scalars
    FROM public.reading_abandonment_operations AS o
    WHERE json_typeof(o.preview) = 'object'
      AND (
           json_typeof(o.preview -> 'mode') IS DISTINCT FROM 'string'
        OR coalesce(json_typeof(o.preview -> 'anchor_issue_id'), 'missing')
            NOT IN ('number', 'null')
        OR (
            json_typeof(o.preview -> 'anchor_issue_id') = 'number'
            AND (o.preview ->> 'anchor_issue_id') !~ '^-?[0-9]+$'
        )
        OR json_typeof(o.preview -> 'scope_hash') IS DISTINCT FROM 'string'
        OR json_typeof(o.preview -> 'discards_unstarted_adoption')
            IS DISTINCT FROM 'boolean'
        OR coalesce(json_typeof(o.preview -> 'discard_generation'), 'missing')
            NOT IN ('object', 'null')
        OR (
            json_typeof(o.preview -> 'discard_generation') = 'object'
            AND (
                 json_typeof(o.preview -> 'discard_generation' -> 'source_list_id')
                     IS DISTINCT FROM 'number'
              OR (o.preview -> 'discard_generation' ->> 'source_list_id')
                     !~ '^-?[0-9]+$'
              OR json_typeof(o.preview -> 'discard_generation' -> 'list_id')
                     IS DISTINCT FROM 'number'
              OR (o.preview -> 'discard_generation' ->> 'list_id')
                     !~ '^-?[0-9]+$'
              OR json_typeof(o.preview -> 'discard_generation' -> 'adoption_id')
                     IS DISTINCT FROM 'number'
              OR (o.preview -> 'discard_generation' ->> 'adoption_id')
                     !~ '^-?[0-9]+$'
            )
        )
        OR (
            json_typeof(o.preview -> 'discards_unstarted_adoption') = 'boolean'
            AND json_typeof(o.preview -> 'discard_generation')
                IN ('object', 'null')
            AND (o.preview ->> 'discards_unstarted_adoption')
                IS DISTINCT FROM CASE
                    WHEN json_typeof(o.preview -> 'discard_generation') = 'object'
                    THEN 'true' ELSE 'false' END
        )
      );

    IF invalid_scalars > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % operations hold scalars or a discard generation outside the pinned shape; nothing was copied',
            invalid_scalars;
    END IF;

    SELECT count(*) INTO mismatched_operations
    FROM public.reading_abandonment_operations AS o
    WHERE json_typeof(o.preview) = 'object'
      AND (
           (o.preview ->> 'mode') IS DISTINCT FROM o.mode
        OR (o.preview ->> 'scope_hash') IS DISTINCT FROM o.scope_hash
        OR (o.preview ->> 'anchor_issue_id') IS DISTINCT FROM o.anchor_issue_id::text
      );

    IF mismatched_operations > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % operations carry a preview whose mode, anchor or scope hash disagrees with the operation row; nothing was copied',
            mismatched_operations;
    END IF;

    SELECT count(*) INTO invalid_arrays
    FROM public.reading_abandonment_operations AS o
    WHERE json_typeof(o.preview) = 'object'
      AND (
           json_typeof(o.preview -> 'series') IS DISTINCT FROM 'array'
        OR json_typeof(o.preview -> 'affected_lists') IS DISTINCT FROM 'array'
        OR json_typeof(o.preview -> 'shared_commitments') IS DISTINCT FROM 'array'
        OR json_typeof(o.preview -> 'reachable_issue_ids') IS DISTINCT FROM 'array'
      );

    IF invalid_arrays > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % operations hold a non-array top-level list; nothing was copied',
            invalid_arrays;
    END IF;

    SELECT count(*) INTO invalid_series_elements
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'series') = 'array'
             THEN o.preview -> 'series' ELSE '[]'::json END
    ) AS s(value)
    WHERE json_typeof(o.preview) = 'object'
      AND (
           json_typeof(s.value) IS DISTINCT FROM 'object'
        OR json_typeof(s.value -> 'thread_id') IS DISTINCT FROM 'number'
        OR (s.value ->> 'thread_id') !~ '^-?[0-9]+$'
        OR json_typeof(s.value -> 'series_title') IS DISTINCT FROM 'string'
        OR coalesce(s.value ->> 'scope', '') NOT IN ('series', 'issue')
        OR json_typeof(s.value -> 'issue_ids') IS DISTINCT FROM 'array'
        OR json_typeof(s.value -> 'excluded_issue_ids') IS DISTINCT FROM 'array'
        OR json_typeof(s.value -> 'protected_issue_ids') IS DISTINCT FROM 'array'
        OR json_typeof(s.value -> 'off_list_issue_count') IS DISTINCT FROM 'number'
        OR (s.value ->> 'off_list_issue_count') !~ '^-?[0-9]+$'
        OR json_typeof(s.value -> 'list_entry_ids') IS DISTINCT FROM 'array'
        OR json_typeof(s.value -> 'shared_commitments') IS DISTINCT FROM 'array'
        OR json_typeof(s.value -> 'protected') IS DISTINCT FROM 'boolean'
      );

    IF invalid_series_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % series elements do not match the pinned shape; nothing was copied',
            invalid_series_elements;
    END IF;

    SELECT count(*) INTO invalid_issue_elements
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'series') = 'array'
             THEN o.preview -> 'series' ELSE '[]'::json END
    ) AS s(value)
    CROSS JOIN LATERAL (VALUES
        (s.value -> 'issue_ids'),
        (s.value -> 'excluded_issue_ids'),
        (s.value -> 'protected_issue_ids')
    ) AS lists(payload)
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::json END
    ) AS e(value)
    WHERE json_typeof(e.value) IS DISTINCT FROM 'number'
       OR (e.value #>> '{}') !~ '^-?[0-9]+$';

    IF invalid_issue_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % series issue ids are not integers; nothing was copied',
            invalid_issue_elements;
    END IF;

    SELECT count(*) INTO invalid_entry_elements
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'series') = 'array'
             THEN o.preview -> 'series' ELSE '[]'::json END
    ) AS s(value)
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(s.value -> 'list_entry_ids') = 'array'
             THEN s.value -> 'list_entry_ids' ELSE '[]'::json END
    ) AS e(value)
    WHERE json_typeof(e.value) IS DISTINCT FROM 'number'
       OR (e.value #>> '{}') !~ '^-?[0-9]+$';

    IF invalid_entry_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % series list entry ids are not integers; nothing was copied',
            invalid_entry_elements;
    END IF;

    SELECT count(*) INTO invalid_commitment_elements
    FROM (
        SELECT s.value -> 'shared_commitments' AS payload
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'series') = 'array'
                 THEN o.preview -> 'series' ELSE '[]'::json END
        ) AS s(value)
        UNION ALL
        SELECT o.preview -> 'shared_commitments'
        FROM public.reading_abandonment_operations AS o
        WHERE json_typeof(o.preview) = 'object'
    ) AS lists
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::json END
    ) AS c(value)
    WHERE json_typeof(c.value) IS DISTINCT FROM 'object'
       OR json_typeof(c.value -> 'kind') IS DISTINCT FROM 'string'
       OR (c.value ->> 'kind') IS DISTINCT FROM 'reading_list'
       OR json_typeof(c.value -> 'id') IS DISTINCT FROM 'number'
       OR (c.value ->> 'id') !~ '^-?[0-9]+$'
       OR json_typeof(c.value -> 'name') IS DISTINCT FROM 'string'
       OR json_typeof(c.value -> 'issue_count') IS DISTINCT FROM 'number'
       OR (c.value ->> 'issue_count') !~ '^-?[0-9]+$';

    IF invalid_commitment_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % shared commitment elements do not match the pinned reading_list shape; nothing was copied',
            invalid_commitment_elements;
    END IF;

    SELECT count(*) INTO invalid_affected_list_elements
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'affected_lists') = 'array'
             THEN o.preview -> 'affected_lists' ELSE '[]'::json END
    ) AS a(value)
    WHERE json_typeof(a.value) IS DISTINCT FROM 'object'
       OR json_typeof(a.value -> 'id') IS DISTINCT FROM 'number'
       OR (a.value ->> 'id') !~ '^-?[0-9]+$'
       OR json_typeof(a.value -> 'name') IS DISTINCT FROM 'string'
       OR json_typeof(a.value -> 'is_source') IS DISTINCT FROM 'boolean'
       OR json_typeof(a.value -> 'shared_issue_count') IS DISTINCT FROM 'number'
       OR (a.value ->> 'shared_issue_count') !~ '^-?[0-9]+$';

    IF invalid_affected_list_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % affected list elements do not match the pinned shape; nothing was copied',
            invalid_affected_list_elements;
    END IF;

    SELECT count(*) INTO invalid_reachable_elements
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'reachable_issue_ids') = 'array'
             THEN o.preview -> 'reachable_issue_ids' ELSE '[]'::json END
    ) AS r(value)
    WHERE json_typeof(r.value) IS DISTINCT FROM 'number'
       OR (r.value #>> '{}') !~ '^-?[0-9]+$';

    IF invalid_reachable_elements > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % reachable issue ids are not integers; nothing was copied',
            invalid_reachable_elements;
    END IF;

    SELECT count(*) INTO orphan_threads
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'series') = 'array'
             THEN o.preview -> 'series' ELSE '[]'::json END
    ) AS s(value)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.threads AS t
        WHERE t.id = (s.value ->> 'thread_id')::integer
    );

    IF orphan_threads > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % series name no threads row; nothing was copied',
            orphan_threads;
    END IF;

    SELECT count(*) INTO orphan_issues
    FROM (
        SELECT (e.value #>> '{}')::integer AS issue_id
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'series') = 'array'
                 THEN o.preview -> 'series' ELSE '[]'::json END
        ) AS s(value)
        CROSS JOIN LATERAL (VALUES
            (s.value -> 'issue_ids'),
            (s.value -> 'excluded_issue_ids'),
            (s.value -> 'protected_issue_ids')
        ) AS lists(payload)
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(lists.payload) = 'array'
                 THEN lists.payload ELSE '[]'::json END
        ) AS e(value)
        UNION ALL
        SELECT (r.value #>> '{}')::integer
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'reachable_issue_ids') = 'array'
                 THEN o.preview -> 'reachable_issue_ids' ELSE '[]'::json END
        ) AS r(value)
    ) AS refs(issue_id)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.issues AS i WHERE i.id = refs.issue_id
    );

    IF orphan_issues > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % issue references name no issues row; nothing was copied',
            orphan_issues;
    END IF;

    SELECT count(*) INTO orphan_entries
    FROM public.reading_abandonment_operations AS o
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(o.preview -> 'series') = 'array'
             THEN o.preview -> 'series' ELSE '[]'::json END
    ) AS s(value)
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(s.value -> 'list_entry_ids') = 'array'
             THEN s.value -> 'list_entry_ids' ELSE '[]'::json END
    ) AS e(value)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.custom_cbl_entries AS c
        WHERE c.id = (e.value #>> '{}')::integer
    );

    IF orphan_entries > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % list entry references name no custom_cbl_entries row; nothing was copied',
            orphan_entries;
    END IF;

    SELECT count(*) INTO orphan_lists
    FROM (
        SELECT (c.value ->> 'id')::integer AS list_id
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'series') = 'array'
                 THEN o.preview -> 'series' ELSE '[]'::json END
        ) AS s(value)
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(s.value -> 'shared_commitments') = 'array'
                 THEN s.value -> 'shared_commitments' ELSE '[]'::json END
        ) AS c(value)
        UNION ALL
        SELECT (c.value ->> 'id')::integer
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'shared_commitments') = 'array'
                 THEN o.preview -> 'shared_commitments' ELSE '[]'::json END
        ) AS c(value)
        UNION ALL
        SELECT (a.value ->> 'id')::integer
        FROM public.reading_abandonment_operations AS o
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(o.preview -> 'affected_lists') = 'array'
                 THEN o.preview -> 'affected_lists' ELSE '[]'::json END
        ) AS a(value)
    ) AS refs(list_id)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.custom_cbl_lists AS l WHERE l.id = refs.list_id
    );

    IF orphan_lists > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % list references name no custom_cbl_lists row; nothing was copied',
            orphan_lists;
    END IF;

    SELECT count(*) INTO orphan_discard_targets
    FROM public.reading_abandonment_operations AS o
    WHERE json_typeof(o.preview -> 'discard_generation') = 'object'
      AND (
           NOT EXISTS (
               SELECT 1 FROM public.cbl_source_lists AS l
               WHERE l.id = (o.preview -> 'discard_generation' ->> 'source_list_id')::integer
           )
        OR NOT EXISTS (
               SELECT 1 FROM public.custom_cbl_lists AS l
               WHERE l.id = (o.preview -> 'discard_generation' ->> 'list_id')::integer
           )
        OR NOT EXISTS (
               SELECT 1 FROM public.global_cbl_definition_adoptions AS a
               WHERE a.id = (o.preview -> 'discard_generation' ->> 'adoption_id')::integer
           )
      );

    IF orphan_discard_targets > 0 THEN
        RAISE EXCEPTION
            'reading_abandonment_preview normalization refused: % discard generations name a missing source list, list or adoption; nothing was copied',
            orphan_discard_targets;
    END IF;
END;
$$;

-- reading-abandonment-preview: backfill
INSERT INTO public.reading_abandonment_previews (
    operation_id,
    discards_unstarted_adoption,
    discard_source_list_id,
    discard_list_id,
    discard_adoption_id
)
SELECT
    o.id,
    (o.preview ->> 'discards_unstarted_adoption')::boolean,
    CASE WHEN json_typeof(o.preview -> 'discard_generation') = 'object'
         THEN (o.preview -> 'discard_generation' ->> 'source_list_id')::integer END,
    CASE WHEN json_typeof(o.preview -> 'discard_generation') = 'object'
         THEN (o.preview -> 'discard_generation' ->> 'list_id')::integer END,
    CASE WHEN json_typeof(o.preview -> 'discard_generation') = 'object'
         THEN (o.preview -> 'discard_generation' ->> 'adoption_id')::integer END
FROM public.reading_abandonment_operations AS o
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_series (
    operation_id,
    position,
    thread_id,
    series_title,
    scope,
    off_list_issue_count,
    protected
)
SELECT
    o.id,
    (s.ordinality - 1)::integer,
    (s.value ->> 'thread_id')::integer,
    s.value ->> 'series_title',
    s.value ->> 'scope',
    (s.value ->> 'off_list_issue_count')::integer,
    (s.value ->> 'protected')::boolean
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'series')
    WITH ORDINALITY AS s(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_series_issues (
    operation_id,
    series_position,
    kind,
    position,
    issue_id
)
SELECT
    o.id,
    (s.ordinality - 1)::integer,
    lists.kind,
    (e.ordinality - 1)::integer,
    (e.value #>> '{}')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'series')
    WITH ORDINALITY AS s(value, ordinality)
CROSS JOIN LATERAL (VALUES
    ('issue', s.value -> 'issue_ids'),
    ('excluded', s.value -> 'excluded_issue_ids'),
    ('protected', s.value -> 'protected_issue_ids')
) AS lists(kind, payload)
CROSS JOIN LATERAL json_array_elements(lists.payload)
    WITH ORDINALITY AS e(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, series_position, kind, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_series_entries (
    operation_id,
    series_position,
    position,
    entry_id
)
SELECT
    o.id,
    (s.ordinality - 1)::integer,
    (e.ordinality - 1)::integer,
    (e.value #>> '{}')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'series')
    WITH ORDINALITY AS s(value, ordinality)
CROSS JOIN LATERAL json_array_elements(s.value -> 'list_entry_ids')
    WITH ORDINALITY AS e(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, series_position, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_series_commitments (
    operation_id,
    series_position,
    position,
    kind,
    list_id,
    name,
    issue_count
)
SELECT
    o.id,
    (s.ordinality - 1)::integer,
    (c.ordinality - 1)::integer,
    c.value ->> 'kind',
    (c.value ->> 'id')::integer,
    c.value ->> 'name',
    (c.value ->> 'issue_count')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'series')
    WITH ORDINALITY AS s(value, ordinality)
CROSS JOIN LATERAL json_array_elements(s.value -> 'shared_commitments')
    WITH ORDINALITY AS c(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, series_position, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_commitments (
    operation_id,
    position,
    kind,
    list_id,
    name,
    issue_count
)
SELECT
    o.id,
    (c.ordinality - 1)::integer,
    c.value ->> 'kind',
    (c.value ->> 'id')::integer,
    c.value ->> 'name',
    (c.value ->> 'issue_count')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'shared_commitments')
    WITH ORDINALITY AS c(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_affected_lists (
    operation_id,
    position,
    list_id,
    name,
    is_source,
    shared_issue_count
)
SELECT
    o.id,
    (a.ordinality - 1)::integer,
    (a.value ->> 'id')::integer,
    a.value ->> 'name',
    (a.value ->> 'is_source')::boolean,
    (a.value ->> 'shared_issue_count')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'affected_lists')
    WITH ORDINALITY AS a(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, position) DO NOTHING;

INSERT INTO public.reading_abandonment_preview_reachable_issues (
    operation_id,
    position,
    issue_id
)
SELECT
    o.id,
    (r.ordinality - 1)::integer,
    (r.value #>> '{}')::integer
FROM public.reading_abandonment_operations AS o
CROSS JOIN LATERAL json_array_elements(o.preview -> 'reachable_issue_ids')
    WITH ORDINALITY AS r(value, ordinality)
WHERE json_typeof(o.preview) = 'object'
ON CONFLICT (operation_id, position) DO NOTHING;
