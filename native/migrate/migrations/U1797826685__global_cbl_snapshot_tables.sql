-- #7651: typed tables for the global reading list snapshots.
--
-- Two tables keep their snapshot data as JSON:
--   global_cbl_personal_state_snapshots (definition_identity_sequence and
--   personal_state_json) and global_cbl_migration_snapshots (snapshot_json).
-- This migration adds typed tables that hold the same data, one row per
-- array element, keyed by snapshot id and array position (ordinal).
-- The JSON columns stay. A later step can drop them.
--
-- The snapshot values are historical evidence. An issue, thread, identity or
-- exclusion id in a snapshot can refer to a row that is gone now. For this
-- reason the typed columns that hold those ids have no foreign key. The only
-- foreign keys go to the parent snapshot row, with ON DELETE CASCADE.
--
-- The read functions at the end rebuild the JSON documents from the typed
-- rows. The reconciliation reader uses them in place of the JSON columns.
-- U1797826686 adds the copy functions, the insert triggers and the backfill.

-- One row per copied personal snapshot. It records that the copy ran and how
-- many array elements it found.
CREATE TABLE public.global_cbl_personal_snapshot_copies (
    snapshot_id integer NOT NULL,
    sequence_entry_count integer NOT NULL,
    state_entry_count integer NOT NULL,
    CONSTRAINT global_cbl_personal_snapshot_copies_pkey PRIMARY KEY (snapshot_id),
    CONSTRAINT global_cbl_personal_snapshot_copies_snapshot_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.global_cbl_personal_state_snapshots(id) ON DELETE CASCADE,
    CONSTRAINT ck_global_cbl_personal_snapshot_copies_counts
        CHECK (sequence_entry_count >= 0 AND state_entry_count >= 0)
);

-- definition_identity_sequence elements.
CREATE TABLE public.global_cbl_personal_snapshot_sequence_entries (
    snapshot_id integer NOT NULL,
    ordinal integer NOT NULL,
    "position" integer NOT NULL,
    identity_key text NOT NULL,
    external_issue_identity_id integer,
    issue_id integer,
    is_checkpoint boolean NOT NULL,
    gate character varying(14) NOT NULL,
    CONSTRAINT global_cbl_personal_snapshot_sequence_entries_pkey
        PRIMARY KEY (snapshot_id, ordinal),
    CONSTRAINT global_cbl_personal_snapshot_sequence_entries_copy_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.global_cbl_personal_snapshot_copies(snapshot_id) ON DELETE CASCADE,
    CONSTRAINT ck_global_cbl_personal_snapshot_sequence_entries_gate
        CHECK ((gate)::text = ANY (ARRAY['none'::text, 'hold'::text, 'after_previous'::text]))
);

-- checkpoint_target_issue_ids of one sequence element.
CREATE TABLE public.global_cbl_personal_snapshot_sequence_targets (
    snapshot_id integer NOT NULL,
    entry_ordinal integer NOT NULL,
    ordinal integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT global_cbl_personal_snapshot_sequence_targets_pkey
        PRIMARY KEY (snapshot_id, entry_ordinal, ordinal),
    CONSTRAINT global_cbl_personal_snapshot_sequence_targets_entry_fkey
        FOREIGN KEY (snapshot_id, entry_ordinal)
        REFERENCES public.global_cbl_personal_snapshot_sequence_entries(snapshot_id, ordinal)
        ON DELETE CASCADE
);

-- personal_state_json elements.
--
-- read_at_style records the text form of read_at in the JSON:
--   'iso' is the JSON timestamp form, for example 2026-01-02T03:04:05.5+00:00.
--   'pg' is the Postgres text form, for example 2026-01-02 03:04:05.5+00.
-- The read function writes read_at back in the same form, in UTC.
CREATE TABLE public.global_cbl_personal_snapshot_states (
    snapshot_id integer NOT NULL,
    ordinal integer NOT NULL,
    identity_key text NOT NULL,
    external_issue_identity_id integer,
    mapped_issue_id integer,
    effective_eligibility character varying(18) NOT NULL,
    rating numeric,
    queue_thread_id integer,
    queue_membership text NOT NULL,
    queue_position integer,
    read boolean NOT NULL,
    read_at timestamp with time zone,
    read_at_style character varying(3),
    read_issue_id integer,
    excluded boolean NOT NULL,
    exclusion_id integer,
    CONSTRAINT global_cbl_personal_snapshot_states_pkey PRIMARY KEY (snapshot_id, ordinal),
    CONSTRAINT global_cbl_personal_snapshot_states_copy_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.global_cbl_personal_snapshot_copies(snapshot_id) ON DELETE CASCADE,
    CONSTRAINT ck_global_cbl_personal_snapshot_states_eligibility
        CHECK ((effective_eligibility)::text = ANY (ARRAY[
            'no_issue'::text, 'excluded'::text, 'read'::text,
            'inactive_thread'::text, 'blocked_dependency'::text, 'eligible'::text
        ])),
    CONSTRAINT ck_global_cbl_personal_snapshot_states_membership
        CHECK (queue_membership <> ''),
    CONSTRAINT ck_global_cbl_personal_snapshot_states_read_at_style
        CHECK ((read_at IS NULL AND read_at_style IS NULL)
            OR (read_at IS NOT NULL AND read_at_style IS NOT NULL
                AND (read_at_style)::text = ANY (ARRAY['iso'::text, 'pg'::text])))
);

-- dependencies of one personal state element.
CREATE TABLE public.global_cbl_personal_snapshot_state_dependencies (
    snapshot_id integer NOT NULL,
    state_ordinal integer NOT NULL,
    ordinal integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT global_cbl_personal_snapshot_state_dependencies_pkey
        PRIMARY KEY (snapshot_id, state_ordinal, ordinal),
    CONSTRAINT global_cbl_personal_snapshot_state_dependencies_state_fkey
        FOREIGN KEY (snapshot_id, state_ordinal)
        REFERENCES public.global_cbl_personal_snapshot_states(snapshot_id, ordinal)
        ON DELETE CASCADE
);

-- snapshot_json top-level fields. One row per copied migration snapshot.
CREATE TABLE public.global_cbl_migration_snapshot_fields (
    snapshot_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    user_id integer NOT NULL,
    name character varying(200) NOT NULL,
    description text,
    mode character varying(9) NOT NULL,
    source_cbl_source_list_id integer,
    source_revision_sha character varying(64),
    source_content_hash character varying(64),
    entry_count integer NOT NULL,
    CONSTRAINT global_cbl_migration_snapshot_fields_pkey PRIMARY KEY (snapshot_id),
    CONSTRAINT global_cbl_migration_snapshot_fields_snapshot_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.global_cbl_migration_snapshots(id) ON DELETE CASCADE,
    CONSTRAINT ck_global_cbl_migration_snapshot_fields_mode
        CHECK ((mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text])),
    CONSTRAINT ck_global_cbl_migration_snapshot_fields_entry_count
        CHECK (entry_count >= 0)
);

-- snapshot_json entries.
CREATE TABLE public.global_cbl_migration_snapshot_entries (
    snapshot_id integer NOT NULL,
    ordinal integer NOT NULL,
    "position" integer NOT NULL,
    issue_id integer,
    is_checkpoint boolean NOT NULL,
    gate character varying(14) NOT NULL,
    CONSTRAINT global_cbl_migration_snapshot_entries_pkey PRIMARY KEY (snapshot_id, ordinal),
    CONSTRAINT global_cbl_migration_snapshot_entries_fields_fkey
        FOREIGN KEY (snapshot_id)
        REFERENCES public.global_cbl_migration_snapshot_fields(snapshot_id) ON DELETE CASCADE,
    CONSTRAINT ck_global_cbl_migration_snapshot_entries_gate
        CHECK ((gate)::text = ANY (ARRAY['none'::text, 'hold'::text, 'after_previous'::text]))
);

-- checkpoint_target_issue_ids of one migration snapshot entry.
CREATE TABLE public.global_cbl_migration_snapshot_entry_targets (
    snapshot_id integer NOT NULL,
    entry_ordinal integer NOT NULL,
    ordinal integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT global_cbl_migration_snapshot_entry_targets_pkey
        PRIMARY KEY (snapshot_id, entry_ordinal, ordinal),
    CONSTRAINT global_cbl_migration_snapshot_entry_targets_entry_fkey
        FOREIGN KEY (snapshot_id, entry_ordinal)
        REFERENCES public.global_cbl_migration_snapshot_entries(snapshot_id, ordinal)
        ON DELETE CASCADE
);

-- The text form of a snapshot read_at value. Pure SQL, no table access.
-- STABLE, not IMMUTABLE: the pg form uses timestamp text output.
CREATE FUNCTION public.global_cbl_snapshot_read_at_text(
    p_read_at timestamp with time zone,
    p_style character varying
) RETURNS text
    LANGUAGE sql STABLE
    AS $$
    SELECT CASE p_style
        WHEN 'iso' THEN (to_json(p_read_at AT TIME ZONE 'UTC') #>> '{}') || '+00:00'
        WHEN 'pg' THEN (p_read_at AT TIME ZONE 'UTC')::text || '+00'
    END
$$;

-- Rebuilds definition_identity_sequence. NULL when the snapshot has no copy.
CREATE FUNCTION public.global_cbl_identity_sequence_json(p_snapshot_id integer)
    RETURNS jsonb
    LANGUAGE plpgsql STABLE
    AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.global_cbl_personal_snapshot_copies c
        WHERE c.snapshot_id = p_snapshot_id
    ) THEN
        RETURN NULL;
    END IF;
    RETURN COALESCE((
        SELECT jsonb_agg(
            jsonb_build_object(
                'position', e."position",
                'external_issue_identity_id', e.external_issue_identity_id,
                'issue_id', e.issue_id,
                'identity_key', e.identity_key,
                'is_checkpoint', e.is_checkpoint,
                'checkpoint_target_issue_ids', COALESCE((
                    SELECT jsonb_agg(t.issue_id ORDER BY t.ordinal)
                    FROM public.global_cbl_personal_snapshot_sequence_targets t
                    WHERE t.snapshot_id = e.snapshot_id AND t.entry_ordinal = e.ordinal
                ), '[]'::jsonb),
                'gate', e.gate
            ) ORDER BY e.ordinal
        )
        FROM public.global_cbl_personal_snapshot_sequence_entries e
        WHERE e.snapshot_id = p_snapshot_id
    ), '[]'::jsonb);
END;
$$;

-- Rebuilds personal_state_json. NULL when the snapshot has no copy.
CREATE FUNCTION public.global_cbl_personal_state_json(p_snapshot_id integer)
    RETURNS jsonb
    LANGUAGE plpgsql STABLE
    AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.global_cbl_personal_snapshot_copies c
        WHERE c.snapshot_id = p_snapshot_id
    ) THEN
        RETURN NULL;
    END IF;
    RETURN COALESCE((
        SELECT jsonb_agg(
            jsonb_build_object(
                'identity_key', s.identity_key,
                'external_issue_identity_id', s.external_issue_identity_id,
                'mapped_issue_id', s.mapped_issue_id,
                'read_marker', jsonb_build_object(
                    'read', s.read,
                    'read_at', public.global_cbl_snapshot_read_at_text(s.read_at, s.read_at_style),
                    'issue_id', s.read_issue_id
                ),
                'rating', s.rating,
                'queue', jsonb_build_object(
                    'thread_id', s.queue_thread_id,
                    'membership', s.queue_membership,
                    'position', s.queue_position
                ),
                'dependencies', COALESCE((
                    SELECT jsonb_agg(d.issue_id ORDER BY d.ordinal)
                    FROM public.global_cbl_personal_snapshot_state_dependencies d
                    WHERE d.snapshot_id = s.snapshot_id AND d.state_ordinal = s.ordinal
                ), '[]'::jsonb),
                'exclusion', jsonb_build_object(
                    'excluded', s.excluded,
                    'exclusion_id', s.exclusion_id
                ),
                'effective_eligibility', s.effective_eligibility
            ) ORDER BY s.ordinal
        )
        FROM public.global_cbl_personal_snapshot_states s
        WHERE s.snapshot_id = p_snapshot_id
    ), '[]'::jsonb);
END;
$$;

-- Rebuilds snapshot_json. NULL when the snapshot has no copy.
CREATE FUNCTION public.global_cbl_migration_snapshot_json(p_snapshot_id integer)
    RETURNS jsonb
    LANGUAGE plpgsql STABLE
    AS $$
BEGIN
    RETURN (
        SELECT jsonb_build_object(
            'custom_cbl_list_id', f.custom_cbl_list_id,
            'user_id', f.user_id,
            'name', f.name,
            'description', f.description,
            'mode', f.mode,
            'source_cbl_source_list_id', f.source_cbl_source_list_id,
            'source_revision_sha', f.source_revision_sha,
            'source_content_hash', f.source_content_hash,
            'entries', COALESCE((
                SELECT jsonb_agg(
                    jsonb_build_object(
                        'position', e."position",
                        'issue_id', e.issue_id,
                        'is_checkpoint', e.is_checkpoint,
                        'checkpoint_target_issue_ids', COALESCE((
                            SELECT jsonb_agg(t.issue_id ORDER BY t.ordinal)
                            FROM public.global_cbl_migration_snapshot_entry_targets t
                            WHERE t.snapshot_id = e.snapshot_id
                              AND t.entry_ordinal = e.ordinal
                        ), '[]'::jsonb),
                        'gate', e.gate
                    ) ORDER BY e.ordinal
                )
                FROM public.global_cbl_migration_snapshot_entries e
                WHERE e.snapshot_id = f.snapshot_id
            ), '[]'::jsonb)
        )
        FROM public.global_cbl_migration_snapshot_fields f
        WHERE f.snapshot_id = p_snapshot_id
    );
END;
$$;

-- The typed rows are insert-only, like the snapshots they copy. An UPDATE
-- stops with an error. A DELETE runs only as the cascade of a parent delete
-- (a nested trigger); a direct DELETE stops with an error.
CREATE FUNCTION public.prevent_global_cbl_snapshot_typed_row_mutation()
    RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF TG_OP = 'DELETE' AND pg_trigger_depth() > 1 THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION '% rows are insert-only (%)', TG_TABLE_NAME, TG_OP;
END;
$$;

DO $$
DECLARE
    v_table text;
BEGIN
    FOREACH v_table IN ARRAY ARRAY[
        'global_cbl_personal_snapshot_copies',
        'global_cbl_personal_snapshot_sequence_entries',
        'global_cbl_personal_snapshot_sequence_targets',
        'global_cbl_personal_snapshot_states',
        'global_cbl_personal_snapshot_state_dependencies',
        'global_cbl_migration_snapshot_fields',
        'global_cbl_migration_snapshot_entries',
        'global_cbl_migration_snapshot_entry_targets'
    ] LOOP
        EXECUTE format(
            'CREATE TRIGGER tr_%1$s_insert_only BEFORE UPDATE OR DELETE ON public.%1$I '
            'FOR EACH ROW EXECUTE FUNCTION public.prevent_global_cbl_snapshot_typed_row_mutation()',
            v_table
        );
    END LOOP;
END $$;
