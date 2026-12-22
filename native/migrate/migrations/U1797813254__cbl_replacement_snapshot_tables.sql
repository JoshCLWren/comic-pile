-- Normalize custom_cbl_replacement_snapshots before/after states and stored
-- responses into typed rows (#7647).
--
-- Additive step only (owner rule 2026-12-20): every JSON column stays and this
-- migration never DROPs, ALTERs or UPDATEs an existing row. The drop step is
-- #7661.
--
-- Source shape (writer evidence at this head,
-- native/roll-service/src/reading_list_replacement.rs):
--   state_json (state_json, lines 301-326):
--     name: string, mode: string (custom_cbl_lists CHECK: strict/loose/
--     unordered), description: string|null, entries[]:
--       issue_id: int, position: int, series_name: string,
--       issue_number: string, is_checkpoint: bool,
--       checkpoint_target_issue_ids: int[], gate: string
--       (custom_cbl_entries CHECK: none/hold/after_previous), skipped: bool
--     overlap_decisions[]: {continuing_external_identity_id: int,
--       waiting_external_identity_id: int}
--     (the saved custom_cbl_overlap_decisions shape; the {overlap_id, choice}
--      inventory in the issue body is the adoption-receipt shape, not this one)
--     after_state_json additionally carries updated_at: string, the Reading
--     List version the replacement wrote.
--   ReplacementCommitResponse / ReplacementUndoResponse (lines 121-155):
--     target_list_id, snapshot_id, updated_at, applied_issue_ids[],
--     preserved_manual_issue_ids[], restored_issue_ids[], replayed.
--
-- The denormalized issue_number/series_name are not copied: the target tables
-- join issues/threads for them, exactly as the read path rebuilds them.
--
-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING, so a replay
-- copies nothing twice. Payloads outside the pinned shape (bad types, duplicate
-- positions/issues, dangling ids, unparseable updated_at) are counted and the
-- migration RAISEs before copying anything, so nothing is silently lost.
--
-- Transition: reads move to these tables (reading_list_replacement.rs and
-- reading_list_replacement_snapshot.rs), while every writer keeps writing the
-- JSON columns too (dual write), so rolling the app back is safe.
--
-- Retention: every child is ON DELETE CASCADE from its snapshot row, so the
-- retention of custom_cbl_replacement_snapshots governs them; no separate
-- growing table needs a purge.

CREATE TABLE IF NOT EXISTS public.cbl_replacement_states (
    snapshot_id integer NOT NULL,
    side text NOT NULL,
    name text NOT NULL,
    mode text NOT NULL,
    description text,
    updated_at timestamp with time zone,
    CONSTRAINT cbl_replacement_states_pkey PRIMARY KEY (snapshot_id, side),
    CONSTRAINT cbl_replacement_states_snapshot_id_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.custom_cbl_replacement_snapshots(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_states_side_check
        CHECK (side = ANY (ARRAY['before'::text, 'after'::text])),
    CONSTRAINT cbl_replacement_states_mode_check
        CHECK (mode = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]))
);

CREATE TABLE IF NOT EXISTS public.cbl_replacement_state_entries (
    snapshot_id integer NOT NULL,
    side text NOT NULL,
    position integer NOT NULL,
    issue_id integer NOT NULL,
    gate text NOT NULL,
    is_checkpoint boolean NOT NULL,
    skipped boolean NOT NULL,
    CONSTRAINT cbl_replacement_state_entries_pkey
        PRIMARY KEY (snapshot_id, side, position),
    CONSTRAINT cbl_replacement_state_entries_issue_key
        UNIQUE (snapshot_id, side, issue_id),
    CONSTRAINT cbl_replacement_state_entries_state_fkey
        FOREIGN KEY (snapshot_id, side)
        REFERENCES public.cbl_replacement_states(snapshot_id, side)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_state_entries_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_state_entries_gate_check
        CHECK (gate = ANY (ARRAY['none'::text, 'hold'::text, 'after_previous'::text])),
    CONSTRAINT cbl_replacement_state_entries_position_check
        CHECK (position >= 0)
);

-- R3 (#7590): every FK has an index whose leading column is the FK column.
-- The primary key already leads (snapshot_id, side); issue_id needs its own.
CREATE INDEX IF NOT EXISTS ix_cbl_replacement_state_entries_issue_id
    ON public.cbl_replacement_state_entries USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.cbl_replacement_state_checkpoint_targets (
    snapshot_id integer NOT NULL,
    side text NOT NULL,
    entry_position integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT cbl_replacement_state_checkpoint_targets_pkey
        PRIMARY KEY (snapshot_id, side, entry_position, issue_id),
    CONSTRAINT cbl_replacement_state_checkpoint_targets_entry_fkey
        FOREIGN KEY (snapshot_id, side, entry_position)
        REFERENCES public.cbl_replacement_state_entries(snapshot_id, side, position)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_state_checkpoint_targets_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_cbl_replacement_state_checkpoint_targets_issue_id
    ON public.cbl_replacement_state_checkpoint_targets USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.cbl_replacement_state_overlap_decisions (
    snapshot_id integer NOT NULL,
    side text NOT NULL,
    continuing_external_identity_id integer NOT NULL,
    waiting_external_identity_id integer NOT NULL,
    CONSTRAINT cbl_replacement_state_overlap_decisions_pkey
        PRIMARY KEY (snapshot_id, side, continuing_external_identity_id,
                     waiting_external_identity_id),
    CONSTRAINT cbl_replacement_state_overlap_decisions_state_fkey
        FOREIGN KEY (snapshot_id, side)
        REFERENCES public.cbl_replacement_states(snapshot_id, side)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_state_overlap_decisions_continuing_fkey
        FOREIGN KEY (continuing_external_identity_id)
        REFERENCES public.external_identities(id)
        ON DELETE RESTRICT,
    CONSTRAINT cbl_replacement_state_overlap_decisions_waiting_fkey
        FOREIGN KEY (waiting_external_identity_id)
        REFERENCES public.external_identities(id)
        ON DELETE RESTRICT,
    CONSTRAINT cbl_replacement_state_overlap_decisions_distinct_check
        CHECK (continuing_external_identity_id <> waiting_external_identity_id)
);

CREATE INDEX IF NOT EXISTS ix_cbl_replacement_state_overlap_continuing
    ON public.cbl_replacement_state_overlap_decisions USING btree (continuing_external_identity_id);

CREATE INDEX IF NOT EXISTS ix_cbl_replacement_state_overlap_waiting
    ON public.cbl_replacement_state_overlap_decisions USING btree (waiting_external_identity_id);

CREATE TABLE IF NOT EXISTS public.cbl_replacement_result_issues (
    snapshot_id integer NOT NULL,
    kind text NOT NULL,
    position integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT cbl_replacement_result_issues_pkey
        PRIMARY KEY (snapshot_id, kind, position),
    CONSTRAINT cbl_replacement_result_issues_issue_key
        UNIQUE (snapshot_id, kind, issue_id),
    CONSTRAINT cbl_replacement_result_issues_snapshot_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.custom_cbl_replacement_snapshots(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_result_issues_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE,
    CONSTRAINT cbl_replacement_result_issues_kind_check
        CHECK (kind = ANY (ARRAY['applied'::text, 'preserved_manual'::text, 'restored'::text])),
    CONSTRAINT cbl_replacement_result_issues_position_check
        CHECK (position >= 0)
);

CREATE INDEX IF NOT EXISTS ix_cbl_replacement_result_issues_issue_id
    ON public.cbl_replacement_result_issues USING btree (issue_id);

CREATE TABLE IF NOT EXISTS public.cbl_replacement_undo_responses (
    snapshot_id integer NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT cbl_replacement_undo_responses_pkey PRIMARY KEY (snapshot_id),
    CONSTRAINT cbl_replacement_undo_responses_snapshot_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.custom_cbl_replacement_snapshots(id)
        ON DELETE CASCADE
);

-- Refuse, before copying anything, any snapshot payload the pinned shape cannot
-- hold. Every message names the count so the deploy log reports what would be
-- lost.
DO $$
DECLARE
    invalid_states bigint;
    invalid_entries bigint;
    invalid_targets bigint;
    negative_positions bigint;
    duplicate_positions bigint;
    duplicate_entry_issues bigint;
    missing_entry_issues bigint;
    missing_target_issues bigint;
    invalid_overlaps bigint;
    missing_overlap_identities bigint;
    duplicate_overlap_pairs bigint;
    invalid_updated_at bigint;
    invalid_responses bigint;
    invalid_undo_response_timestamps bigint;
    duplicate_result_issues bigint;
    missing_result_issues bigint;
BEGIN
    -- State envelope: object with an entries array; scalar fields are the
    -- types the read path expects (missing name/mode fall back exactly as the
    -- old read path did: '' and 'strict').
    SELECT count(*) INTO invalid_states
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    WHERE jsonb_typeof(state.payload) IS DISTINCT FROM 'object'
       OR jsonb_typeof(state.payload -> 'entries') IS DISTINCT FROM 'array'
       OR (state.payload ? 'name'
           AND jsonb_typeof(state.payload -> 'name') NOT IN ('string', 'null'))
       OR (state.payload ? 'description'
           AND jsonb_typeof(state.payload -> 'description') NOT IN ('string', 'null'))
       OR (state.payload ? 'mode'
           AND jsonb_typeof(state.payload -> 'mode') NOT IN ('string', 'null'))
       OR (jsonb_typeof(state.payload -> 'mode') = 'string'
           AND state.payload ->> 'mode' NOT IN ('strict', 'loose', 'unordered'))
       OR (state.payload ? 'updated_at'
           AND jsonb_typeof(state.payload -> 'updated_at') NOT IN ('string', 'null'))
       OR (state.payload ? 'overlap_decisions'
           AND jsonb_typeof(state.payload -> 'overlap_decisions') IS DISTINCT FROM 'array');

    IF invalid_states > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % before/after state payloads are not objects with an entries array and typed scalar fields; nothing was copied',
            invalid_states;
    END IF;

    -- Entry element shape.
    SELECT count(*) INTO invalid_entries
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries') AS entry(value)
    WHERE jsonb_typeof(entry.value) IS DISTINCT FROM 'object'
       OR jsonb_typeof(entry.value -> 'issue_id') IS DISTINCT FROM 'number'
       OR (entry.value ->> 'issue_id') !~ '^-?[0-9]+$'
       OR (entry.value ? 'position'
           AND (jsonb_typeof(entry.value -> 'position') IS DISTINCT FROM 'number'
                OR (entry.value ->> 'position') !~ '^-?[0-9]+$'))
       OR (entry.value ? 'gate'
           AND (jsonb_typeof(entry.value -> 'gate') IS DISTINCT FROM 'string'
                OR entry.value ->> 'gate' NOT IN ('none', 'hold', 'after_previous')))
       OR (entry.value ? 'is_checkpoint'
           AND jsonb_typeof(entry.value -> 'is_checkpoint') IS DISTINCT FROM 'boolean')
       OR (entry.value ? 'skipped'
           AND jsonb_typeof(entry.value -> 'skipped') IS DISTINCT FROM 'boolean')
       OR (entry.value ? 'checkpoint_target_issue_ids'
           AND jsonb_typeof(entry.value -> 'checkpoint_target_issue_ids') IS DISTINCT FROM 'array');

    IF invalid_entries > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % state entries do not match the pinned entry shape; nothing was copied',
            invalid_entries;
    END IF;

    -- Checkpoint target elements are integer issue ids.
    SELECT count(*) INTO invalid_targets
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries') AS entry(value)
    CROSS JOIN LATERAL jsonb_array_elements(entry.value -> 'checkpoint_target_issue_ids') AS target(value)
    WHERE jsonb_typeof(target.value) IS DISTINCT FROM 'number'
       OR (target.value #>> '{}') !~ '^-?[0-9]+$';

    IF invalid_targets > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % checkpoint target elements are not integer issue ids; nothing was copied',
            invalid_targets;
    END IF;

    -- Positions are non-negative and unique per side; one issue appears once.
    WITH entries AS (
        SELECT s.id AS snapshot_id, state.side, entry.value AS payload, entry.ordinality
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                                   ('after', s.after_state_json)) AS state(side, payload)
        CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries')
             WITH ORDINALITY AS entry(value, ordinality)
    ), keyed AS (
        SELECT snapshot_id, side,
               COALESCE((payload ->> 'position')::integer, (ordinality - 1)::integer) AS position,
               (payload ->> 'issue_id')::integer AS issue_id
        FROM entries
    )
    SELECT
        (SELECT count(*) FROM keyed WHERE position < 0),
        (SELECT count(*) FROM (
            SELECT 1 FROM keyed GROUP BY snapshot_id, side, position HAVING count(*) > 1
         ) AS duplicate),
        (SELECT count(*) FROM (
            SELECT 1 FROM keyed GROUP BY snapshot_id, side, issue_id HAVING count(*) > 1
         ) AS duplicate)
    INTO negative_positions, duplicate_positions, duplicate_entry_issues;

    IF negative_positions > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % state entries hold a negative position; nothing was copied',
            negative_positions;
    END IF;

    IF duplicate_positions > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % before/after sides repeat an entry position; nothing was copied',
            duplicate_positions;
    END IF;

    IF duplicate_entry_issues > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % before/after sides repeat an issue; nothing was copied',
            duplicate_entry_issues;
    END IF;

    -- Entry issue ids must exist (real FK, ADR R2).
    SELECT count(*) INTO missing_entry_issues
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries') AS entry(value)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.issues AS i WHERE i.id = (entry.value ->> 'issue_id')::integer
    );

    IF missing_entry_issues > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % state entries name an issue_id with no issues row; nothing was copied',
            missing_entry_issues;
    END IF;

    -- Checkpoint targets must exist too.
    SELECT count(*) INTO missing_target_issues
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                               ('after', s.after_state_json)) AS state(side, payload)
    CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries') AS entry(value)
    CROSS JOIN LATERAL jsonb_array_elements_text(entry.value -> 'checkpoint_target_issue_ids') AS target(value)
    WHERE NOT EXISTS (
        SELECT 1 FROM public.issues AS i WHERE i.id = target.value::integer
    );

    IF missing_target_issues > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % checkpoint target ids have no issues row; nothing was copied',
            missing_target_issues;
    END IF;

    -- Overlap decisions: pairs of distinct, existing external identities.
    -- Each check is a plain SELECT ... INTO over one aliased subquery: a bare
    -- CTE before INTO is not a query PL/pgSQL can assign from, and OVERLAPS is
    -- a reserved word, so neither can be a CTE name here.
    SELECT count(*) INTO invalid_overlaps
    FROM (
        SELECT s.id AS snapshot_id, state.side, decision.value AS payload
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                                   ('after', s.after_state_json)) AS state(side, payload)
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof(state.payload -> 'overlap_decisions') = 'array'
                    THEN state.payload -> 'overlap_decisions'
                ELSE '[]'::jsonb
            END
        ) AS decision(value)
    ) AS overlap_rows
    WHERE jsonb_typeof(payload) IS DISTINCT FROM 'object'
       OR jsonb_typeof(payload -> 'continuing_external_identity_id') IS DISTINCT FROM 'number'
       OR jsonb_typeof(payload -> 'waiting_external_identity_id') IS DISTINCT FROM 'number'
       OR (payload ->> 'continuing_external_identity_id') !~ '^-?[0-9]+$'
       OR (payload ->> 'waiting_external_identity_id') !~ '^-?[0-9]+$'
       OR (payload ->> 'continuing_external_identity_id')
          = (payload ->> 'waiting_external_identity_id');

    IF invalid_overlaps > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % overlap decisions are not distinct integer identity pairs; nothing was copied',
            invalid_overlaps;
    END IF;

    SELECT count(*) INTO missing_overlap_identities
    FROM (
        SELECT s.id AS snapshot_id, state.side, decision.value AS payload
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                                   ('after', s.after_state_json)) AS state(side, payload)
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof(state.payload -> 'overlap_decisions') = 'array'
                    THEN state.payload -> 'overlap_decisions'
                ELSE '[]'::jsonb
            END
        ) AS decision(value)
    ) AS overlap_rows
    WHERE NOT EXISTS (
            SELECT 1 FROM public.external_identities AS ei
            WHERE ei.id = (payload ->> 'continuing_external_identity_id')::integer
        )
       OR NOT EXISTS (
            SELECT 1 FROM public.external_identities AS ei
            WHERE ei.id = (payload ->> 'waiting_external_identity_id')::integer
        );

    IF missing_overlap_identities > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % overlap decisions name an external identity with no row; nothing was copied',
            missing_overlap_identities;
    END IF;

    SELECT count(*) INTO duplicate_overlap_pairs
    FROM (
        SELECT 1
        FROM (
            SELECT s.id AS snapshot_id, state.side, decision.value AS payload
            FROM public.custom_cbl_replacement_snapshots AS s
            CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                                       ('after', s.after_state_json)) AS state(side, payload)
            CROSS JOIN LATERAL jsonb_array_elements(
                CASE
                    WHEN jsonb_typeof(state.payload -> 'overlap_decisions') = 'array'
                        THEN state.payload -> 'overlap_decisions'
                    ELSE '[]'::jsonb
                END
            ) AS decision(value)
        ) AS overlap_rows
        GROUP BY snapshot_id, side,
                 payload ->> 'continuing_external_identity_id',
                 payload ->> 'waiting_external_identity_id'
        HAVING count(*) > 1
    ) AS duplicate;

    IF duplicate_overlap_pairs > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % overlap decisions repeat a pair; nothing was copied',
            duplicate_overlap_pairs;
    END IF;

    -- after_state_json.updated_at must be a real timestamptz.
    SELECT count(*) INTO invalid_updated_at
    FROM public.custom_cbl_replacement_snapshots AS s
    WHERE jsonb_typeof(s.after_state_json -> 'updated_at') = 'string'
      AND NOT pg_input_is_valid(s.after_state_json ->> 'updated_at', 'timestamptz');

    IF invalid_updated_at > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_states normalization refused: % after states hold an updated_at that is not a timestamp; nothing was copied',
            invalid_updated_at;
    END IF;

    -- Stored responses: object with integer id arrays.
    SELECT count(*) INTO invalid_responses
    FROM public.custom_cbl_replacement_snapshots AS s
    WHERE (s.response_json IS NOT NULL
           AND (jsonb_typeof(s.response_json) IS DISTINCT FROM 'object'
                OR jsonb_typeof(s.response_json -> 'applied_issue_ids') IS DISTINCT FROM 'array'
                OR jsonb_typeof(s.response_json -> 'preserved_manual_issue_ids') IS DISTINCT FROM 'array'))
       OR (s.undo_response_json IS NOT NULL
           AND (jsonb_typeof(s.undo_response_json) IS DISTINCT FROM 'object'
                OR jsonb_typeof(s.undo_response_json -> 'restored_issue_ids') IS DISTINCT FROM 'array'));

    IF invalid_responses > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_result_issues normalization refused: % stored responses are not objects with integer id arrays; nothing was copied',
            invalid_responses;
    END IF;

    -- Undo replay must preserve the version returned by the original Undo,
    -- not the list's version at the time a later retry happens.
    SELECT count(*) INTO invalid_undo_response_timestamps
    FROM public.custom_cbl_replacement_snapshots AS s
    WHERE s.undo_response_json IS NOT NULL
      AND (jsonb_typeof(s.undo_response_json -> 'updated_at') IS DISTINCT FROM 'string'
           OR NOT pg_input_is_valid(s.undo_response_json ->> 'updated_at', 'timestamptz'));

    IF invalid_undo_response_timestamps > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_undo_responses normalization refused: % stored undo responses have no valid updated_at timestamp; nothing was copied',
            invalid_undo_response_timestamps;
    END IF;

    SELECT count(*) INTO invalid_responses
    FROM public.custom_cbl_replacement_snapshots AS s
    CROSS JOIN LATERAL (VALUES (s.response_json -> 'applied_issue_ids'),
                               (s.response_json -> 'preserved_manual_issue_ids'),
                               (s.undo_response_json -> 'restored_issue_ids')) AS ids(payload)
    CROSS JOIN LATERAL jsonb_array_elements(ids.payload) AS element(value)
    WHERE jsonb_typeof(element.value) IS DISTINCT FROM 'number'
       OR (element.value #>> '{}') !~ '^-?[0-9]+$';

    IF invalid_responses > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_result_issues normalization refused: % stored response id elements are not integers; nothing was copied',
            invalid_responses;
    END IF;

    -- One id appears once per response array.
    SELECT count(*) INTO duplicate_result_issues
    FROM (
        SELECT s.id, 'applied', element.value
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'applied_issue_ids') AS element(value)
        GROUP BY s.id, element.value HAVING count(*) > 1
        UNION ALL
        SELECT s.id, 'preserved_manual', element.value
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'preserved_manual_issue_ids') AS element(value)
        GROUP BY s.id, element.value HAVING count(*) > 1
        UNION ALL
        SELECT s.id, 'restored', element.value
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.undo_response_json -> 'restored_issue_ids') AS element(value)
        GROUP BY s.id, element.value HAVING count(*) > 1
    ) AS duplicate;

    IF duplicate_result_issues > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_result_issues normalization refused: % stored response arrays repeat an issue id; nothing was copied',
            duplicate_result_issues;
    END IF;

    -- Response issue ids must exist (real FK).
    SELECT count(*) INTO missing_result_issues
    FROM (
        SELECT s.id, element.value::integer AS issue_id
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'applied_issue_ids') AS element(value)
        UNION ALL
        SELECT s.id, element.value::integer
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'preserved_manual_issue_ids') AS element(value)
        UNION ALL
        SELECT s.id, element.value::integer
        FROM public.custom_cbl_replacement_snapshots AS s
        CROSS JOIN LATERAL jsonb_array_elements_text(s.undo_response_json -> 'restored_issue_ids') AS element(value)
    ) AS result
    WHERE NOT EXISTS (
        SELECT 1 FROM public.issues AS i WHERE i.id = result.issue_id
    );

    IF missing_result_issues > 0 THEN
        RAISE EXCEPTION
            'cbl_replacement_result_issues normalization refused: % stored response issue ids have no issues row; nothing was copied',
            missing_result_issues;
    END IF;
END;
$$;

INSERT INTO public.cbl_replacement_states
    (snapshot_id, side, name, mode, description, updated_at)
SELECT s.id, 'before',
       COALESCE(s.before_state_json ->> 'name', ''),
       COALESCE(s.before_state_json ->> 'mode', 'strict'),
       s.before_state_json ->> 'description',
       NULL
FROM public.custom_cbl_replacement_snapshots AS s
ON CONFLICT (snapshot_id, side) DO NOTHING;

INSERT INTO public.cbl_replacement_states
    (snapshot_id, side, name, mode, description, updated_at)
SELECT s.id, 'after',
       COALESCE(s.after_state_json ->> 'name', ''),
       COALESCE(s.after_state_json ->> 'mode', 'strict'),
       s.after_state_json ->> 'description',
       (s.after_state_json ->> 'updated_at')::timestamptz
FROM public.custom_cbl_replacement_snapshots AS s
ON CONFLICT (snapshot_id, side) DO NOTHING;

INSERT INTO public.cbl_replacement_state_entries
    (snapshot_id, side, position, issue_id, gate, is_checkpoint, skipped)
SELECT s.id, state.side,
       COALESCE((entry.value ->> 'position')::integer, (entry.ordinality - 1)::integer),
       (entry.value ->> 'issue_id')::integer,
       COALESCE(entry.value ->> 'gate', 'none'),
       COALESCE((entry.value ->> 'is_checkpoint')::boolean, false),
       COALESCE((entry.value ->> 'skipped')::boolean, false)
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                           ('after', s.after_state_json)) AS state(side, payload)
CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries')
     WITH ORDINALITY AS entry(value, ordinality)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_replacement_state_checkpoint_targets
    (snapshot_id, side, entry_position, issue_id)
SELECT s.id, state.side,
       COALESCE((entry.value ->> 'position')::integer, (entry.ordinality - 1)::integer),
       target.value::integer
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                           ('after', s.after_state_json)) AS state(side, payload)
CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'entries')
     WITH ORDINALITY AS entry(value, ordinality)
CROSS JOIN LATERAL jsonb_array_elements_text(entry.value -> 'checkpoint_target_issue_ids') AS target(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_replacement_state_overlap_decisions
    (snapshot_id, side, continuing_external_identity_id, waiting_external_identity_id)
SELECT s.id, state.side,
       (decision.value ->> 'continuing_external_identity_id')::integer,
       (decision.value ->> 'waiting_external_identity_id')::integer
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL (VALUES ('before', s.before_state_json),
                           ('after', s.after_state_json)) AS state(side, payload)
CROSS JOIN LATERAL jsonb_array_elements(state.payload -> 'overlap_decisions') AS decision(value)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_replacement_result_issues
    (snapshot_id, kind, position, issue_id)
SELECT s.id, 'applied', (element.ordinality - 1)::integer, element.value::integer
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'applied_issue_ids')
     WITH ORDINALITY AS element(value, ordinality)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_replacement_undo_responses (snapshot_id, updated_at)
SELECT s.id, (s.undo_response_json ->> 'updated_at')::timestamptz
FROM public.custom_cbl_replacement_snapshots AS s
WHERE s.undo_response_json IS NOT NULL
ON CONFLICT (snapshot_id) DO NOTHING;

INSERT INTO public.cbl_replacement_result_issues
    (snapshot_id, kind, position, issue_id)
SELECT s.id, 'preserved_manual', (element.ordinality - 1)::integer, element.value::integer
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL jsonb_array_elements_text(s.response_json -> 'preserved_manual_issue_ids')
     WITH ORDINALITY AS element(value, ordinality)
ON CONFLICT DO NOTHING;

INSERT INTO public.cbl_replacement_result_issues
    (snapshot_id, kind, position, issue_id)
SELECT s.id, 'restored', (element.ordinality - 1)::integer, element.value::integer
FROM public.custom_cbl_replacement_snapshots AS s
CROSS JOIN LATERAL jsonb_array_elements_text(s.undo_response_json -> 'restored_issue_ids')
     WITH ORDINALITY AS element(value, ordinality)
ON CONFLICT DO NOTHING;
