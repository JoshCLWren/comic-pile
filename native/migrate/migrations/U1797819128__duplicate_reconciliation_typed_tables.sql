-- Normalize issue_duplicate_reconciliations.details and .undo_snapshot into
-- typed tables (#7654).
--
-- Additive step only (owner rule 2026-12-20): both JSON columns stay, and this
-- migration never DROPs, ALTERs or UPDATEs an existing row. The drop step is
-- #7662.
--
-- Source shape pinned from the last writer of the feature, removed by #7009
-- (native/roll-service/src/issue_duplicate_reconciliation.rs at 4b083be43):
--   details: {moved_event_ids: int[], moved_mapping_ids: int[],
--             moved_list_entry_ids: int[],
--             moved_event_origins: [{event_id: int, original_issue_id: int}],
--             moved_mapping_origins: [{mapping_id: int, original_issue_id: int}],
--             moved_list_entry_origins: [{entry_id: int,
--                                         original_issue_id: int}],
--             suppressed_duplicate_issue_ids: int[],
--             undo_snapshot_id: null, warnings: string[]}
--   undo_snapshot: {canonical_issue_id: int, duplicate_issue_ids: int[],
--                   canonical: <issue evidence>, duplicates: [<issue evidence>]}
--   <issue evidence>: {issue_id: int, thread_id: int, thread_title: string,
--                      issue_number: string, status: string,
--                      read_at: string|null, created_at: string,
--                      merged_into_issue_id: int|null,
--                      comicvine_issue_id: string|null,
--                      comicvine_volume_id: int|null,
--                      comicvine_issue_number: string|null,
--                      comicvine_story_number: string|null,
--                      rating_events: [...], read_events: [...],
--                      list_memberships: [...],
--                      is_synthetic_placeholder_read: bool}
--
-- Only the before-state the read path consumed is copied: issue_id, role,
-- status and read_at (undo_reconciliation read exactly those fields). The
-- evidence-only fields fed the preview UI removed in #7009 and were never read
-- by undo; the old JSON column keeps them until #7662. details.undo_snapshot_id
-- is always null at write and the read path substitutes the reconciliation row
-- id, so it is derived from the primary key instead of stored.
--
-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING, so a replay
-- copies nothing twice. Payloads outside the pinned shape (wrong JSON types,
-- non-integer ids, unparseable read_at) are counted and the migration RAISEs
-- before copying anything, so nothing is silently lost.
--
-- Retention: every child is ON DELETE CASCADE from its reconciliation row, so
-- the 90-day expiry on issue_duplicate_reconciliations governs them; no new
-- growing table needs a purge. The parent purge itself is tracked in #7590.
--
-- There is no reader or writer of the two JSON columns at this head: #7009
-- removed the feature. When one returns it must read these tables and dual
-- write the JSON columns until #7662.

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_undo_issues (
    reconciliation_id bigint NOT NULL,
    issue_id integer NOT NULL,
    role text NOT NULL,
    status text NOT NULL,
    read_at timestamp with time zone,
    CONSTRAINT issue_duplicate_reconciliation_undo_issues_pkey
        PRIMARY KEY (reconciliation_id, issue_id),
    CONSTRAINT issue_duplicate_reconciliation_undo_issues_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_undo_issues_issue_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_undo_issues_role_check
        CHECK (role = ANY (ARRAY['canonical'::text, 'duplicate'::text]))
);

-- R3 (#7590): the primary key leads with reconciliation_id; issue_id needs its
-- own index for the FK and for lookups by issue.
CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_undo_issues_issue_id
    ON public.issue_duplicate_reconciliation_undo_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_moved_events (
    reconciliation_id bigint NOT NULL,
    event_id integer NOT NULL,
    original_issue_id integer,
    CONSTRAINT issue_duplicate_reconciliation_moved_events_pkey
        PRIMARY KEY (reconciliation_id, event_id),
    CONSTRAINT issue_duplicate_reconciliation_moved_events_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_events_event_fkey
        FOREIGN KEY (event_id) REFERENCES public.events(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_events_issue_fkey
        FOREIGN KEY (original_issue_id) REFERENCES public.issues(id)
        ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_events_event_id
    ON public.issue_duplicate_reconciliation_moved_events USING btree (event_id);
CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_events_issue_id
    ON public.issue_duplicate_reconciliation_moved_events USING btree (original_issue_id);

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_moved_mappings (
    reconciliation_id bigint NOT NULL,
    mapping_id integer NOT NULL,
    original_issue_id integer,
    CONSTRAINT issue_duplicate_reconciliation_moved_mappings_pkey
        PRIMARY KEY (reconciliation_id, mapping_id),
    CONSTRAINT issue_duplicate_reconciliation_moved_mappings_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_mappings_mapping_fkey
        FOREIGN KEY (mapping_id)
        REFERENCES public.issue_external_identity_mappings(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_mappings_issue_fkey
        FOREIGN KEY (original_issue_id) REFERENCES public.issues(id)
        ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_mappings_mapping_id
    ON public.issue_duplicate_reconciliation_moved_mappings USING btree (mapping_id);
CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_mappings_issue_id
    ON public.issue_duplicate_reconciliation_moved_mappings USING btree (original_issue_id);

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_moved_list_entries (
    reconciliation_id bigint NOT NULL,
    entry_id integer NOT NULL,
    original_issue_id integer,
    CONSTRAINT issue_duplicate_reconciliation_moved_list_entries_pkey
        PRIMARY KEY (reconciliation_id, entry_id),
    CONSTRAINT issue_duplicate_reconciliation_moved_list_entries_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_list_entries_entry_fkey
        FOREIGN KEY (entry_id) REFERENCES public.custom_cbl_entries(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_moved_list_entries_issue_fkey
        FOREIGN KEY (original_issue_id) REFERENCES public.issues(id)
        ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_list_entries_entry_id
    ON public.issue_duplicate_reconciliation_moved_list_entries USING btree (entry_id);
CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_moved_list_entries_issue_id
    ON public.issue_duplicate_reconciliation_moved_list_entries USING btree (original_issue_id);

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_suppressed_issues (
    reconciliation_id bigint NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT issue_duplicate_reconciliation_suppressed_issues_pkey
        PRIMARY KEY (reconciliation_id, issue_id),
    CONSTRAINT issue_duplicate_reconciliation_suppressed_issues_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_suppressed_issues_issue_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_suppressed_issues_issue_id
    ON public.issue_duplicate_reconciliation_suppressed_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_warnings (
    reconciliation_id bigint NOT NULL,
    ordinal integer NOT NULL,
    message text NOT NULL,
    CONSTRAINT issue_duplicate_reconciliation_warnings_pkey
        PRIMARY KEY (reconciliation_id, ordinal),
    CONSTRAINT issue_duplicate_reconciliation_warnings_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_warnings_ordinal_check
        CHECK (ordinal >= 0)
);

-- duplicate-reconciliation: backfill
--
-- Refuse, before copying anything, any payload the pinned shape cannot hold.
DO $$
DECLARE
    invalid_details bigint;
    invalid_detail_arrays bigint;
    invalid_id_elements bigint;
    invalid_origins bigint;
    invalid_warnings bigint;
    invalid_undo_envelope bigint;
    invalid_undo_entries bigint;
    duplicate_undo_issues bigint;
BEGIN
    -- details is NOT NULL DEFAULT '{}': it must be an object.
    SELECT count(*) INTO invalid_details
    FROM public.issue_duplicate_reconciliations AS r
    WHERE jsonb_typeof(r.details) IS DISTINCT FROM 'object';

    IF invalid_details > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % details payloads are not objects; nothing was copied',
            invalid_details;
    END IF;

    -- Every details key we copy is either absent or an array.
    SELECT count(*) INTO invalid_detail_arrays
    FROM public.issue_duplicate_reconciliations AS r
    CROSS JOIN LATERAL (VALUES
        ('moved_event_ids'), ('moved_mapping_ids'), ('moved_list_entry_ids'),
        ('suppressed_duplicate_issue_ids'), ('moved_event_origins'),
        ('moved_mapping_origins'), ('moved_list_entry_origins'), ('warnings')
    ) AS detail_key(name)
    WHERE r.details ? detail_key.name
      AND jsonb_typeof(r.details -> detail_key.name) IS DISTINCT FROM 'array';

    IF invalid_detail_arrays > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % details keys are not arrays; nothing was copied',
            invalid_detail_arrays;
    END IF;

    -- Integer id arrays: every element is a positive integer.
    SELECT count(*) INTO invalid_id_elements
    FROM public.issue_duplicate_reconciliations AS r
    CROSS JOIN LATERAL (VALUES
        (r.details -> 'moved_event_ids'),
        (r.details -> 'moved_mapping_ids'),
        (r.details -> 'moved_list_entry_ids'),
        (r.details -> 'suppressed_duplicate_issue_ids')
    ) AS ids(payload)
    CROSS JOIN LATERAL jsonb_array_elements(COALESCE(ids.payload, '[]'::jsonb))
         AS element(value)
    WHERE jsonb_typeof(element.value) IS DISTINCT FROM 'number'
       OR (element.value #>> '{}') !~ '^[1-9][0-9]*$';

    IF invalid_id_elements > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % details id elements are not positive integers; nothing was copied',
            invalid_id_elements;
    END IF;

    -- Origin pairs: objects with a positive integer moved id and issue id.
    SELECT count(*) INTO invalid_origins
    FROM public.issue_duplicate_reconciliations AS r
    CROSS JOIN LATERAL (VALUES
        ('moved_event_origins', 'event_id'),
        ('moved_mapping_origins', 'mapping_id'),
        ('moved_list_entry_origins', 'entry_id')
    ) AS origins(detail_key, id_key)
    CROSS JOIN LATERAL jsonb_array_elements(
        COALESCE(r.details -> origins.detail_key, '[]'::jsonb)
    ) AS origin(value)
    WHERE jsonb_typeof(origin.value) IS DISTINCT FROM 'object'
       OR jsonb_typeof(origin.value -> origins.id_key) IS DISTINCT FROM 'number'
       OR (origin.value ->> origins.id_key) !~ '^[1-9][0-9]*$'
       OR jsonb_typeof(origin.value -> 'original_issue_id') IS DISTINCT FROM 'number'
       OR (origin.value ->> 'original_issue_id') !~ '^[1-9][0-9]*$';

    IF invalid_origins > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % moved-origin entries are not positive integer id pairs; nothing was copied',
            invalid_origins;
    END IF;

    -- Warnings are strings.
    SELECT count(*) INTO invalid_warnings
    FROM public.issue_duplicate_reconciliations AS r
    CROSS JOIN LATERAL jsonb_array_elements(
        COALESCE(r.details -> 'warnings', '[]'::jsonb)
    ) AS warning(value)
    WHERE jsonb_typeof(warning.value) IS DISTINCT FROM 'string';

    IF invalid_warnings > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % details warnings are not strings; nothing was copied',
            invalid_warnings;
    END IF;

    -- undo_snapshot is null or an object with a canonical object and a
    -- duplicates array.
    SELECT count(*) INTO invalid_undo_envelope
    FROM public.issue_duplicate_reconciliations AS r
    WHERE r.undo_snapshot IS NOT NULL
      AND (jsonb_typeof(r.undo_snapshot) IS DISTINCT FROM 'object'
           OR jsonb_typeof(r.undo_snapshot -> 'canonical') IS DISTINCT FROM 'object'
           OR jsonb_typeof(r.undo_snapshot -> 'duplicates') IS DISTINCT FROM 'array');

    IF invalid_undo_envelope > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % undo snapshots are not objects with canonical and duplicates; nothing was copied',
            invalid_undo_envelope;
    END IF;

    -- Every canonical/duplicate entry carries a positive issue id, a string
    -- status, and a null, absent or timestamptz-parseable read_at.
    SELECT count(*) INTO invalid_undo_entries
    FROM public.issue_duplicate_reconciliations AS r
    CROSS JOIN LATERAL (
        SELECT r.undo_snapshot -> 'canonical' AS value
        UNION ALL
        SELECT element.value
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(r.undo_snapshot -> 'duplicates') = 'array'
                 THEN r.undo_snapshot -> 'duplicates'
                 ELSE '[]'::jsonb END
        ) AS element(value)
    ) AS entry
    WHERE r.undo_snapshot IS NOT NULL
      AND (jsonb_typeof(entry.value) IS DISTINCT FROM 'object'
           OR jsonb_typeof(entry.value -> 'issue_id') IS DISTINCT FROM 'number'
           OR (entry.value ->> 'issue_id') !~ '^[1-9][0-9]*$'
           OR jsonb_typeof(entry.value -> 'status') IS DISTINCT FROM 'string'
           OR jsonb_typeof(entry.value -> 'read_at') NOT IN ('string', 'null')
           OR (jsonb_typeof(entry.value -> 'read_at') = 'string'
               AND NOT pg_input_is_valid(entry.value ->> 'read_at', 'timestamptz')));

    IF invalid_undo_entries > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % undo snapshot issue entries have an invalid issue_id, status or read_at; nothing was copied',
            invalid_undo_entries;
    END IF;

    -- One row per issue: canonical and duplicates never repeat an issue.
    SELECT count(*) INTO duplicate_undo_issues
    FROM (
        SELECT r.id, entry.value ->> 'issue_id' AS issue_id
        FROM public.issue_duplicate_reconciliations AS r
        CROSS JOIN LATERAL (
            SELECT r.undo_snapshot -> 'canonical' AS value
            UNION ALL
            SELECT element.value
            FROM jsonb_array_elements(
                CASE WHEN jsonb_typeof(r.undo_snapshot -> 'duplicates') = 'array'
                     THEN r.undo_snapshot -> 'duplicates'
                     ELSE '[]'::jsonb END
            ) AS element(value)
        ) AS entry
        WHERE r.undo_snapshot IS NOT NULL
        GROUP BY r.id, entry.value ->> 'issue_id'
        HAVING count(*) > 1
    ) AS duplicate;

    IF duplicate_undo_issues > 0 THEN
        RAISE EXCEPTION
            'issue_duplicate_reconciliations normalization refused: % undo snapshots repeat an issue; nothing was copied',
            duplicate_undo_issues;
    END IF;
END;
$$;

INSERT INTO public.issue_duplicate_reconciliation_undo_issues
    (reconciliation_id, issue_id, role, status, read_at)
SELECT r.id,
       (entry.value ->> 'issue_id')::integer,
       entry.role,
       entry.value ->> 'status',
       (entry.value ->> 'read_at')::timestamptz
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL (
    SELECT r.undo_snapshot -> 'canonical' AS value, 'canonical'::text AS role
    UNION ALL
    SELECT element.value, 'duplicate'::text
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(r.undo_snapshot -> 'duplicates') = 'array'
             THEN r.undo_snapshot -> 'duplicates'
             ELSE '[]'::jsonb END
    ) AS element(value)
) AS entry
WHERE r.undo_snapshot IS NOT NULL
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_moved_events
    (reconciliation_id, event_id, original_issue_id)
SELECT r.id,
       (origin.value ->> 'event_id')::integer,
       (origin.value ->> 'original_issue_id')::integer
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_event_origins', '[]'::jsonb)
) AS origin(value)
ON CONFLICT DO NOTHING;

-- An id without an origin keeps the id (the origin table already holds the
-- paired rows above).
INSERT INTO public.issue_duplicate_reconciliation_moved_events
    (reconciliation_id, event_id, original_issue_id)
SELECT r.id, (element.value #>> '{}')::integer, NULL
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_event_ids', '[]'::jsonb)
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_moved_mappings
    (reconciliation_id, mapping_id, original_issue_id)
SELECT r.id,
       (origin.value ->> 'mapping_id')::integer,
       (origin.value ->> 'original_issue_id')::integer
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_mapping_origins', '[]'::jsonb)
) AS origin(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_moved_mappings
    (reconciliation_id, mapping_id, original_issue_id)
SELECT r.id, (element.value #>> '{}')::integer, NULL
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_mapping_ids', '[]'::jsonb)
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_moved_list_entries
    (reconciliation_id, entry_id, original_issue_id)
SELECT r.id,
       (origin.value ->> 'entry_id')::integer,
       (origin.value ->> 'original_issue_id')::integer
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_list_entry_origins', '[]'::jsonb)
) AS origin(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_moved_list_entries
    (reconciliation_id, entry_id, original_issue_id)
SELECT r.id, (element.value #>> '{}')::integer, NULL
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'moved_list_entry_ids', '[]'::jsonb)
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_suppressed_issues
    (reconciliation_id, issue_id)
SELECT r.id, (element.value #>> '{}')::integer
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'suppressed_duplicate_issue_ids', '[]'::jsonb)
) AS element(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.issue_duplicate_reconciliation_warnings
    (reconciliation_id, ordinal, message)
SELECT r.id,
       (warning.ordinality - 1)::integer,
       warning.value #>> '{}'
FROM public.issue_duplicate_reconciliations AS r
CROSS JOIN LATERAL jsonb_array_elements(
    COALESCE(r.details -> 'warnings', '[]'::jsonb)
) WITH ORDINALITY AS warning(value, ordinality)
ON CONFLICT DO NOTHING;
