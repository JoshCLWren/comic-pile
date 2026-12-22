-- Normalize the idempotency receipt payloads into typed rows (#7648).
--
-- Additive step only (owner rule 2026-12-20): both JSON columns stay and this
-- migration never DROPs, ALTERs or UPDATEs an existing row. The drop step is
-- the linked drop issue in the #7656-#7662 series. During the transition the
-- application dual-writes: it writes these rows and the old JSON column in the
-- same transaction, and reads these rows. Rolling the app back is safe because
-- the JSON column is still complete.
--
-- Pinned source shape (writers at this head):
--   native/roll-service/src/catalog_commit.rs::CommitResponse
--     idempotency_key, confirmed_issue_ids[], already_confirmed_issue_ids[],
--     needs_review_issue_ids[], hydration_queued_issue_ids[],
--     series_mapping {provider, external_id, status, evidence_source},
--     refused_rows[] {row_id, issue_id?, thread_id?, reason_code,
--                     correlation_id},
--     cover_outcomes[] {row_id, issue_id?, thread_id?, status,
--                       reason_code?}
--   native/roll-service/src/issue_identity/commit_request.rs::
--   CblAdoptionCommitResponseWire
--     custom_cbl_list_id, list_version, name, reused_positions[],
--     created_positions[], excluded_positions[], unresolved_positions[],
--     selections?, overlap_decisions?
--   `series_mapping.provider`/`external_id` are the (provider, 'series',
--   external_id) key of external_identities; each issue/thread id is an
--   issues(id)/threads(id) reference; each position is a source CBL position.
--   `overlap_decisions` is the committed [{overlap_id, choice}] array.
--   `selections` stays opaque JSON (it mirrors custom_cbl_source_links.
--   selections_json) and is not normalized here.
--
-- Legacy shapes that stay acceptable (nothing is copied for them, exactly like
-- the whole-list object the issue says not to keep): a cbl payload that is a
-- whole custom_cbl_lists object, a plan_id/source object, or NULL. Unknown keys
-- are ignored. A known key with the wrong type, an element outside the pinned
-- shape, or a series mapping with no external_identities row is refused below
-- and the migration RAISEs before copying anything.
--
-- Deleted references (#7648 production repair): an issue or thread id in a
-- receipt can name a row that a reader deleted after the commit. Every child
-- FK is ON DELETE CASCADE, so had these tables existed, that delete would have
-- removed the child row. The copy therefore skips such ids and RAISEs a NOTICE
-- with their count. The JSON column stays complete, so nothing is lost.
--
-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING, so a replay
-- copies nothing twice. Each list keeps its JSON order in `position`/`ordinal`.
--
-- Retention: every child table is owned by its receipt (ON DELETE CASCADE) and
-- the receipts are already deleted with their reader/list, so no separate purge
-- path is needed.

CREATE TABLE IF NOT EXISTS public.catalog_commit_receipt_series (
    receipt_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    status text NOT NULL,
    evidence_source text NOT NULL,
    CONSTRAINT catalog_commit_receipt_series_pkey
        PRIMARY KEY (receipt_id),
    CONSTRAINT catalog_commit_receipt_series_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.catalog_commit_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_series_external_identity_id_fkey
        FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id)
        ON DELETE CASCADE
);

-- R3 (#7590): every FK has an index whose leading column is the FK column.
-- receipt_id is the primary key; external_identity_id needs its own.
CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_series_external_identity_id
    ON public.catalog_commit_receipt_series USING btree (external_identity_id);

CREATE TABLE IF NOT EXISTS public.catalog_commit_receipt_issues (
    receipt_id integer NOT NULL,
    outcome text NOT NULL,
    position integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT catalog_commit_receipt_issues_pkey
        PRIMARY KEY (receipt_id, outcome, position),
    CONSTRAINT catalog_commit_receipt_issues_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.catalog_commit_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_issues_outcome_check CHECK (
        outcome IN ('confirmed', 'already_confirmed', 'needs_review', 'hydration_queued')
    ),
    CONSTRAINT catalog_commit_receipt_issues_position_check CHECK (position >= 0)
);

CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_issues_issue_id
    ON public.catalog_commit_receipt_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.catalog_commit_receipt_covers (
    receipt_id integer NOT NULL,
    position integer NOT NULL,
    row_id text NOT NULL,
    issue_id integer,
    thread_id integer,
    status text NOT NULL,
    reason_code text,
    CONSTRAINT catalog_commit_receipt_covers_pkey
        PRIMARY KEY (receipt_id, position),
    CONSTRAINT catalog_commit_receipt_covers_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.catalog_commit_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_covers_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_covers_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_covers_status_check CHECK (
        status IN ('saved', 'unchanged', 'unresolved')
    ),
    CONSTRAINT catalog_commit_receipt_covers_position_check CHECK (position >= 0)
);

CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_covers_issue_id
    ON public.catalog_commit_receipt_covers USING btree (issue_id);
CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_covers_thread_id
    ON public.catalog_commit_receipt_covers USING btree (thread_id);

CREATE TABLE IF NOT EXISTS public.catalog_commit_receipt_refused_rows (
    receipt_id integer NOT NULL,
    position integer NOT NULL,
    row_id text NOT NULL,
    issue_id integer,
    thread_id integer,
    reason_code text NOT NULL,
    correlation_id text NOT NULL,
    CONSTRAINT catalog_commit_receipt_refused_rows_pkey
        PRIMARY KEY (receipt_id, position),
    CONSTRAINT catalog_commit_receipt_refused_rows_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.catalog_commit_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_refused_rows_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_refused_rows_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id)
        ON DELETE CASCADE,
    CONSTRAINT catalog_commit_receipt_refused_rows_position_check CHECK (position >= 0)
);

CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_refused_rows_issue_id
    ON public.catalog_commit_receipt_refused_rows USING btree (issue_id);
CREATE INDEX IF NOT EXISTS ix_catalog_commit_receipt_refused_rows_thread_id
    ON public.catalog_commit_receipt_refused_rows USING btree (thread_id);

CREATE TABLE IF NOT EXISTS public.cbl_adoption_receipt_positions (
    receipt_id integer NOT NULL,
    outcome text NOT NULL,
    ordinal integer NOT NULL,
    position integer NOT NULL,
    CONSTRAINT cbl_adoption_receipt_positions_pkey
        PRIMARY KEY (receipt_id, outcome, ordinal),
    CONSTRAINT cbl_adoption_receipt_positions_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.cbl_adoption_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_adoption_receipt_positions_outcome_check CHECK (
        outcome IN ('created', 'reused', 'unresolved', 'excluded')
    ),
    CONSTRAINT cbl_adoption_receipt_positions_ordinal_check CHECK (ordinal >= 0),
    CONSTRAINT cbl_adoption_receipt_positions_position_check CHECK (position >= 0)
);

CREATE TABLE IF NOT EXISTS public.cbl_adoption_receipt_overlap_decisions (
    receipt_id integer NOT NULL,
    ordinal integer NOT NULL,
    overlap_id text NOT NULL,
    choice text NOT NULL,
    CONSTRAINT cbl_adoption_receipt_overlap_decisions_pkey
        PRIMARY KEY (receipt_id, ordinal),
    CONSTRAINT cbl_adoption_receipt_overlap_decisions_receipt_id_fkey
        FOREIGN KEY (receipt_id) REFERENCES public.cbl_adoption_receipts(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_adoption_receipt_overlap_decisions_ordinal_check CHECK (ordinal >= 0)
);

-- Refuse, before copying anything, any row the pinned shape cannot hold. The
-- messages name the count so the deploy log reports what would be lost.
DO $$
DECLARE
    invalid_receipts bigint;
    invalid_id_lists bigint;
    invalid_id_elements bigint;
    invalid_series bigint;
    orphan_series bigint;
    invalid_cover_lists bigint;
    invalid_cover_elements bigint;
    invalid_refused_lists bigint;
    invalid_refused_elements bigint;
    invalid_cbl_receipts bigint;
    invalid_cbl_scalars bigint;
    invalid_cbl_position_lists bigint;
    invalid_cbl_position_elements bigint;
    invalid_cbl_overlap_lists bigint;
    invalid_cbl_overlap_elements bigint;
    deleted_issue_elements bigint;
    deleted_cover_elements bigint;
BEGIN
    -- A JSON null payload carries nothing to copy, exactly like SQL NULL.
    SELECT count(*) INTO invalid_receipts
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) NOT IN ('object', 'null');

    IF invalid_receipts > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog_commit_receipts rows hold a non-object response_json; nothing was copied',
            invalid_receipts;
    END IF;

    SELECT count(*) INTO invalid_id_lists
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL (VALUES
        (r.response_json -> 'confirmed_issue_ids'),
        (r.response_json -> 'already_confirmed_issue_ids'),
        (r.response_json -> 'needs_review_issue_ids'),
        (r.response_json -> 'hydration_queued_issue_ids')
    ) AS lists(payload)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND lists.payload IS NOT NULL
      AND json_typeof(lists.payload) <> 'null'
      AND json_typeof(lists.payload) IS DISTINCT FROM 'array';

    IF invalid_id_lists > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog issue id lists are not arrays; nothing was copied',
            invalid_id_lists;
    END IF;

    SELECT count(*) INTO invalid_id_elements
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL (VALUES
        (r.response_json -> 'confirmed_issue_ids'),
        (r.response_json -> 'already_confirmed_issue_ids'),
        (r.response_json -> 'needs_review_issue_ids'),
        (r.response_json -> 'hydration_queued_issue_ids')
    ) AS lists(payload)
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::json END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND (
           json_typeof(element.value) IS DISTINCT FROM 'number'
        OR (element.value #>> '{}') !~ '^-?[0-9]+$'
      );

    IF invalid_id_elements > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog issue id elements are not integers; nothing was copied',
            invalid_id_elements;
    END IF;

    SELECT count(*) INTO invalid_series
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND r.response_json -> 'series_mapping' IS NOT NULL
      AND (
           json_typeof(r.response_json -> 'series_mapping') IS DISTINCT FROM 'object'
        OR json_typeof(r.response_json -> 'series_mapping' -> 'provider')
            IS DISTINCT FROM 'string'
        OR json_typeof(r.response_json -> 'series_mapping' -> 'external_id')
            IS DISTINCT FROM 'string'
        OR json_typeof(r.response_json -> 'series_mapping' -> 'status')
            IS DISTINCT FROM 'string'
        OR json_typeof(r.response_json -> 'series_mapping' -> 'evidence_source')
            IS DISTINCT FROM 'string'
      );

    IF invalid_series > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog series_mapping objects do not match the pinned shape; nothing was copied',
            invalid_series;
    END IF;

    SELECT count(*) INTO orphan_series
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND json_typeof(r.response_json -> 'series_mapping') = 'object'
      AND json_typeof(r.response_json -> 'series_mapping' -> 'provider') = 'string'
      AND json_typeof(r.response_json -> 'series_mapping' -> 'external_id') = 'string'
      AND NOT EXISTS (
          SELECT 1 FROM public.external_identities AS e
          WHERE e.provider = r.response_json -> 'series_mapping' ->> 'provider'
            AND e.entity_type = 'series'
            AND e.external_id = r.response_json -> 'series_mapping' ->> 'external_id'
      );

    IF orphan_series > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog series_mapping objects name no external_identities row; nothing was copied',
            orphan_series;
    END IF;

    SELECT count(*) INTO invalid_cover_lists
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND r.response_json -> 'cover_outcomes' IS NOT NULL
      AND json_typeof(r.response_json -> 'cover_outcomes') IS DISTINCT FROM 'array';

    IF invalid_cover_lists > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog cover_outcomes are not arrays; nothing was copied',
            invalid_cover_lists;
    END IF;

    SELECT count(*) INTO invalid_cover_elements
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(r.response_json -> 'cover_outcomes') = 'array'
             THEN r.response_json -> 'cover_outcomes' ELSE '[]'::json END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND (
           json_typeof(element.value) IS DISTINCT FROM 'object'
        OR json_typeof(element.value -> 'row_id') IS DISTINCT FROM 'string'
        OR coalesce(json_typeof(element.value -> 'issue_id'), 'missing')
            NOT IN ('number', 'null')
        OR (
            json_typeof(element.value -> 'issue_id') = 'number'
            AND (element.value ->> 'issue_id') !~ '^-?[0-9]+$'
        )
        OR coalesce(json_typeof(element.value -> 'thread_id'), 'missing')
            NOT IN ('number', 'null')
        OR (
            json_typeof(element.value -> 'thread_id') = 'number'
            AND (element.value ->> 'thread_id') !~ '^-?[0-9]+$'
        )
        OR json_typeof(element.value -> 'status') IS DISTINCT FROM 'string'
        OR (element.value ->> 'status') NOT IN ('saved', 'unchanged', 'unresolved')
        -- reason_code is optional: CoverOutcome.reason_code is
        -- skip_serializing_if = Option::is_none (cover_persist.rs:56), so a
        -- legitimate saved/unchanged row omits the key entirely. Absent is the
        -- writer's canonical encoding; a present value must still be a string
        -- or null.
        OR coalesce(json_typeof(element.value -> 'reason_code'), 'missing')
            NOT IN ('string', 'null', 'missing')
      );

    IF invalid_cover_elements > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog cover_outcomes elements do not match the pinned shape; nothing was copied',
            invalid_cover_elements;
    END IF;

    SELECT count(*) INTO invalid_refused_lists
    FROM public.catalog_commit_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND r.response_json -> 'refused_rows' IS NOT NULL
      AND json_typeof(r.response_json -> 'refused_rows') IS DISTINCT FROM 'array';

    IF invalid_refused_lists > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog refused_rows are not arrays; nothing was copied',
            invalid_refused_lists;
    END IF;

    SELECT count(*) INTO invalid_refused_elements
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(r.response_json -> 'refused_rows') = 'array'
             THEN r.response_json -> 'refused_rows' ELSE '[]'::json END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND (
           json_typeof(element.value) IS DISTINCT FROM 'object'
        OR json_typeof(element.value -> 'row_id') IS DISTINCT FROM 'string'
        OR coalesce(json_typeof(element.value -> 'issue_id'), 'missing')
            NOT IN ('number', 'null')
        OR coalesce(json_typeof(element.value -> 'thread_id'), 'missing')
            NOT IN ('number', 'null')
        OR json_typeof(element.value -> 'reason_code') IS DISTINCT FROM 'string'
        OR json_typeof(element.value -> 'correlation_id') IS DISTINCT FROM 'string'
      );

    IF invalid_refused_elements > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % catalog refused_rows elements do not match the pinned shape; nothing was copied',
            invalid_refused_elements;
    END IF;

    SELECT count(*) INTO invalid_cbl_receipts
    FROM public.cbl_adoption_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) NOT IN ('object', 'null');

    IF invalid_cbl_receipts > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl_adoption_receipts rows hold a non-object response_json; nothing was copied',
            invalid_cbl_receipts;
    END IF;

    SELECT count(*) INTO invalid_cbl_scalars
    FROM public.cbl_adoption_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) = 'object'
      AND (
           (
               r.response_json -> 'custom_cbl_list_id' IS NOT NULL
               AND jsonb_typeof(r.response_json -> 'custom_cbl_list_id') <> 'null'
               AND (
                   jsonb_typeof(r.response_json -> 'custom_cbl_list_id') <> 'number'
                   OR (r.response_json ->> 'custom_cbl_list_id') !~ '^-?[0-9]+$'
               )
           )
        OR (
               r.response_json -> 'list_version' IS NOT NULL
               AND jsonb_typeof(r.response_json -> 'list_version') <> 'null'
               AND (
                   jsonb_typeof(r.response_json -> 'list_version') <> 'number'
                   OR (r.response_json ->> 'list_version') !~ '^-?[0-9]+$'
               )
           )
        OR (
               r.response_json -> 'name' IS NOT NULL
               AND jsonb_typeof(r.response_json -> 'name') <> 'null'
               AND jsonb_typeof(r.response_json -> 'name') <> 'string'
           )
      );

    IF invalid_cbl_scalars > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl response scalars do not match the pinned shape; nothing was copied',
            invalid_cbl_scalars;
    END IF;

    SELECT count(*) INTO invalid_cbl_position_lists
    FROM public.cbl_adoption_receipts AS r
    CROSS JOIN LATERAL (VALUES
        (r.response_json -> 'created_positions'),
        (r.response_json -> 'reused_positions'),
        (r.response_json -> 'unresolved_positions'),
        (r.response_json -> 'excluded_positions')
    ) AS lists(payload)
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) = 'object'
      AND lists.payload IS NOT NULL
      AND jsonb_typeof(lists.payload) <> 'null'
      AND jsonb_typeof(lists.payload) IS DISTINCT FROM 'array';

    IF invalid_cbl_position_lists > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl position lists are not arrays; nothing was copied',
            invalid_cbl_position_lists;
    END IF;

    SELECT count(*) INTO invalid_cbl_position_elements
    FROM public.cbl_adoption_receipts AS r
    CROSS JOIN LATERAL (VALUES
        (r.response_json -> 'created_positions'),
        (r.response_json -> 'reused_positions'),
        (r.response_json -> 'unresolved_positions'),
        (r.response_json -> 'excluded_positions')
    ) AS lists(payload)
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) = 'object'
      AND (
           jsonb_typeof(element.value) IS DISTINCT FROM 'number'
        OR (element.value #>> '{}') !~ '^-?[0-9]+$'
      );

    IF invalid_cbl_position_elements > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl position elements are not integers; nothing was copied',
            invalid_cbl_position_elements;
    END IF;

    SELECT count(*) INTO invalid_cbl_overlap_lists
    FROM public.cbl_adoption_receipts AS r
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) = 'object'
      AND r.response_json -> 'overlap_decisions' IS NOT NULL
      AND jsonb_typeof(r.response_json -> 'overlap_decisions') <> 'null'
      AND jsonb_typeof(r.response_json -> 'overlap_decisions') IS DISTINCT FROM 'array';

    IF invalid_cbl_overlap_lists > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl overlap_decisions are not arrays; nothing was copied',
            invalid_cbl_overlap_lists;
    END IF;

    SELECT count(*) INTO invalid_cbl_overlap_elements
    FROM public.cbl_adoption_receipts AS r
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(r.response_json -> 'overlap_decisions') = 'array'
             THEN r.response_json -> 'overlap_decisions' ELSE '[]'::jsonb END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND jsonb_typeof(r.response_json) = 'object'
      AND (
           jsonb_typeof(element.value) IS DISTINCT FROM 'object'
        OR jsonb_typeof(element.value -> 'overlap_id') IS DISTINCT FROM 'string'
        OR jsonb_typeof(element.value -> 'choice') IS DISTINCT FROM 'string'
      );

    IF invalid_cbl_overlap_elements > 0 THEN
        RAISE EXCEPTION
            'idempotency receipt normalization refused: % cbl overlap_decisions elements do not match the pinned {overlap_id, choice} shape; nothing was copied',
            invalid_cbl_overlap_elements;
    END IF;

    -- Counted, not refused: these ids name deleted rows (see the header).
    SELECT count(*) INTO deleted_issue_elements
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL (VALUES
        (r.response_json -> 'confirmed_issue_ids'),
        (r.response_json -> 'already_confirmed_issue_ids'),
        (r.response_json -> 'needs_review_issue_ids'),
        (r.response_json -> 'hydration_queued_issue_ids')
    ) AS lists(payload)
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(lists.payload) = 'array'
             THEN lists.payload ELSE '[]'::json END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND NOT EXISTS (
          SELECT 1 FROM public.issues AS i
          WHERE i.id = (element.value #>> '{}')::integer
      );

    IF deleted_issue_elements > 0 THEN
        RAISE NOTICE
            'idempotency receipt normalization skipped % issue id elements that name deleted issues',
            deleted_issue_elements;
    END IF;

    SELECT count(*) INTO deleted_cover_elements
    FROM public.catalog_commit_receipts AS r
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(r.response_json -> 'cover_outcomes') = 'array'
             THEN r.response_json -> 'cover_outcomes' ELSE '[]'::json END
    ) AS element(value)
    WHERE r.response_json IS NOT NULL
      AND json_typeof(r.response_json) = 'object'
      AND (
          (element.value ->> 'issue_id' IS NOT NULL AND NOT EXISTS (
              SELECT 1 FROM public.issues AS i
              WHERE i.id = (element.value ->> 'issue_id')::integer))
          OR (element.value ->> 'thread_id' IS NOT NULL AND NOT EXISTS (
              SELECT 1 FROM public.threads AS t
              WHERE t.id = (element.value ->> 'thread_id')::integer))
      );

    IF deleted_cover_elements > 0 THEN
        RAISE NOTICE
            'idempotency receipt normalization skipped % cover_outcomes elements that name a deleted issue or thread',
            deleted_cover_elements;
    END IF;
END;
$$;

INSERT INTO public.catalog_commit_receipt_series (
    receipt_id,
    external_identity_id,
    status,
    evidence_source
)
SELECT
    r.id,
    e.id,
    r.response_json -> 'series_mapping' ->> 'status',
    r.response_json -> 'series_mapping' ->> 'evidence_source'
FROM public.catalog_commit_receipts AS r
JOIN public.external_identities AS e
  ON e.provider = r.response_json -> 'series_mapping' ->> 'provider'
 AND e.entity_type = 'series'
 AND e.external_id = r.response_json -> 'series_mapping' ->> 'external_id'
WHERE r.response_json IS NOT NULL
  AND json_typeof(r.response_json) = 'object'
  AND json_typeof(r.response_json -> 'series_mapping') = 'object'
ON CONFLICT (receipt_id) DO NOTHING;

INSERT INTO public.catalog_commit_receipt_issues (
    receipt_id,
    outcome,
    position,
    issue_id
)
SELECT
    r.id,
    lists.outcome,
    (element.ordinality - 1)::integer,
    (element.value #>> '{}')::integer
FROM public.catalog_commit_receipts AS r
CROSS JOIN LATERAL (VALUES
    ('confirmed', r.response_json -> 'confirmed_issue_ids'),
    ('already_confirmed', r.response_json -> 'already_confirmed_issue_ids'),
    ('needs_review', r.response_json -> 'needs_review_issue_ids'),
    ('hydration_queued', r.response_json -> 'hydration_queued_issue_ids')
) AS lists(outcome, payload)
CROSS JOIN LATERAL json_array_elements(
    CASE WHEN json_typeof(lists.payload) = 'array'
         THEN lists.payload ELSE '[]'::json END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.response_json IS NOT NULL
  AND json_typeof(r.response_json) = 'object'
  AND EXISTS (
      SELECT 1 FROM public.issues AS i
      WHERE i.id = (element.value #>> '{}')::integer
  )
ON CONFLICT (receipt_id, outcome, position) DO NOTHING;

INSERT INTO public.catalog_commit_receipt_covers (
    receipt_id,
    position,
    row_id,
    issue_id,
    thread_id,
    status,
    reason_code
)
SELECT
    r.id,
    (element.ordinality - 1)::integer,
    element.value ->> 'row_id',
    (element.value ->> 'issue_id')::integer,
    (element.value ->> 'thread_id')::integer,
    element.value ->> 'status',
    element.value ->> 'reason_code'
FROM public.catalog_commit_receipts AS r
CROSS JOIN LATERAL json_array_elements(
    CASE WHEN json_typeof(r.response_json -> 'cover_outcomes') = 'array'
         THEN r.response_json -> 'cover_outcomes' ELSE '[]'::json END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.response_json IS NOT NULL
  AND json_typeof(r.response_json) = 'object'
  AND (element.value ->> 'issue_id' IS NULL OR EXISTS (
      SELECT 1 FROM public.issues AS i
      WHERE i.id = (element.value ->> 'issue_id')::integer))
  AND (element.value ->> 'thread_id' IS NULL OR EXISTS (
      SELECT 1 FROM public.threads AS t
      WHERE t.id = (element.value ->> 'thread_id')::integer))
ON CONFLICT (receipt_id, position) DO NOTHING;

INSERT INTO public.catalog_commit_receipt_refused_rows (
    receipt_id,
    position,
    row_id,
    issue_id,
    thread_id,
    reason_code,
    correlation_id
)
SELECT
    r.id,
    (element.ordinality - 1)::integer,
    element.value ->> 'row_id',
    i.id,
    t.id,
    element.value ->> 'reason_code',
    element.value ->> 'correlation_id'
FROM public.catalog_commit_receipts AS r
CROSS JOIN LATERAL json_array_elements(
    CASE WHEN json_typeof(r.response_json -> 'refused_rows') = 'array'
         THEN r.response_json -> 'refused_rows' ELSE '[]'::json END
) WITH ORDINALITY AS element(value, ordinality)
-- A refused row is diagnostic: keep only ids that still reference a row.
LEFT JOIN public.issues AS i ON i.id = (element.value ->> 'issue_id')::integer
LEFT JOIN public.threads AS t ON t.id = (element.value ->> 'thread_id')::integer
WHERE r.response_json IS NOT NULL
  AND json_typeof(r.response_json) = 'object'
ON CONFLICT (receipt_id, position) DO NOTHING;

INSERT INTO public.cbl_adoption_receipt_positions (
    receipt_id,
    outcome,
    ordinal,
    position
)
SELECT
    r.id,
    lists.outcome,
    (element.ordinality - 1)::integer,
    (element.value #>> '{}')::integer
FROM public.cbl_adoption_receipts AS r
CROSS JOIN LATERAL (VALUES
    ('created', r.response_json -> 'created_positions'),
    ('reused', r.response_json -> 'reused_positions'),
    ('unresolved', r.response_json -> 'unresolved_positions'),
    ('excluded', r.response_json -> 'excluded_positions')
) AS lists(outcome, payload)
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(lists.payload) = 'array'
         THEN lists.payload ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.response_json IS NOT NULL
  AND jsonb_typeof(r.response_json) = 'object'
ON CONFLICT (receipt_id, outcome, ordinal) DO NOTHING;

INSERT INTO public.cbl_adoption_receipt_overlap_decisions (
    receipt_id,
    ordinal,
    overlap_id,
    choice
)
SELECT
    r.id,
    (element.ordinality - 1)::integer,
    element.value ->> 'overlap_id',
    element.value ->> 'choice'
FROM public.cbl_adoption_receipts AS r
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(r.response_json -> 'overlap_decisions') = 'array'
         THEN r.response_json -> 'overlap_decisions' ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.response_json IS NOT NULL
  AND jsonb_typeof(r.response_json) = 'object'
ON CONFLICT (receipt_id, ordinal) DO NOTHING;
