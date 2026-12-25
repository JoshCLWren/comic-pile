-- #7596 release 1: checkpoints are removed, not rebuilt as join tables
-- (owner decision 2026-12-22; production holds no checkpoint flag or target
-- in any table or saved copy). This migration is additive only:
-- 
-- - The three snapshot entry tables whose is_checkpoint column is NOT NULL
--   with no default get DEFAULT false, so code that stops writing the column
--   can still insert.
-- - The four snapshot read/copy functions stop reading checkpoint fields.
--   Rebuilt documents no longer carry is_checkpoint or
--   checkpoint_target_issue_ids. A saved copy written before this release
--   still matches and restores: the copy functions accept the old keys only
--   when they hold false / an empty list, and compare against the stored
--   document with those keys removed. A copy that holds a real checkpoint
--   value stops with an error instead of silently losing it.
-- 
-- No column or table is dropped here. Release 2 drops the checkpoint columns
-- and target tables after this release is live, stopping if any holds a
-- value. The after_previous and hold gates are unchanged.
-- 
ALTER TABLE public.cbl_replacement_state_entries
    ALTER COLUMN is_checkpoint SET DEFAULT false;
ALTER TABLE public.global_cbl_personal_snapshot_sequence_entries
    ALTER COLUMN is_checkpoint SET DEFAULT false;
ALTER TABLE public.global_cbl_migration_snapshot_entries
    ALTER COLUMN is_checkpoint SET DEFAULT false;
-- 
-- Rebuilds definition_identity_sequence without checkpoint fields.
-- NULL when the snapshot has no copy.
CREATE OR REPLACE FUNCTION public.global_cbl_identity_sequence_json(p_snapshot_id integer)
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
                'gate', e.gate
            ) ORDER BY e.ordinal
        )
        FROM public.global_cbl_personal_snapshot_sequence_entries e
        WHERE e.snapshot_id = p_snapshot_id
    ), '[]'::jsonb);
END;
$$;
-- 
-- Rebuilds snapshot_json without checkpoint fields.
-- NULL when the snapshot has no copy.
CREATE OR REPLACE FUNCTION public.global_cbl_migration_snapshot_json(p_snapshot_id integer)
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
-- 
-- Copies one personal snapshot. Checkpoint keys from a pre-removal writer
-- are accepted only as false / empty; anything else stops the copy.
CREATE OR REPLACE FUNCTION public.global_cbl_copy_personal_state_snapshot(p_snapshot_id integer)
    RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    v_sequence jsonb;
    v_state jsonb;
    v_sequence_stripped jsonb;
BEGIN
    SELECT s.definition_identity_sequence, s.personal_state_json
    INTO v_sequence, v_state
    FROM public.global_cbl_personal_state_snapshots s
    WHERE s.id = p_snapshot_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'global CBL personal snapshot % does not exist', p_snapshot_id;
    END IF;
    IF jsonb_typeof(v_sequence) IS DISTINCT FROM 'array'
        OR jsonb_typeof(v_state) IS DISTINCT FROM 'array' THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: definition_identity_sequence and personal_state_json must be arrays',
            p_snapshot_id;
    END IF;
    IF EXISTS (
        SELECT 1
        FROM jsonb_array_elements(v_sequence) AS x(e)
        WHERE (x.e ? 'is_checkpoint'
            AND (x.e -> 'is_checkpoint') IS DISTINCT FROM 'false'::jsonb)
           OR (x.e ? 'checkpoint_target_issue_ids'
            AND x.e -> 'checkpoint_target_issue_ids' IS DISTINCT FROM '[]'::jsonb)
    ) THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: checkpoint values are retired and must be empty',
            p_snapshot_id;
    END IF;

    INSERT INTO public.global_cbl_personal_snapshot_copies
        (snapshot_id, sequence_entry_count, state_entry_count)
    VALUES (p_snapshot_id, jsonb_array_length(v_sequence), jsonb_array_length(v_state));

    INSERT INTO public.global_cbl_personal_snapshot_sequence_entries (
        snapshot_id, ordinal, "position", identity_key, external_issue_identity_id,
        issue_id, gate
    )
    SELECT
        p_snapshot_id,
        x.ordinal,
        (x.e ->> 'position')::integer,
        x.e ->> 'identity_key',
        (x.e ->> 'external_issue_identity_id')::integer,
        (x.e ->> 'issue_id')::integer,
        x.e ->> 'gate'
    FROM jsonb_array_elements(v_sequence) WITH ORDINALITY AS x(e, ordinal);

    INSERT INTO public.global_cbl_personal_snapshot_states (
        snapshot_id, ordinal, identity_key, external_issue_identity_id, mapped_issue_id,
        effective_eligibility, rating, queue_thread_id, queue_membership, queue_position,
        read, read_at, read_at_style, read_issue_id, excluded, exclusion_id
    )
    SELECT
        p_snapshot_id,
        x.ordinal,
        x.e ->> 'identity_key',
        (x.e ->> 'external_issue_identity_id')::integer,
        (x.e ->> 'mapped_issue_id')::integer,
        x.e ->> 'effective_eligibility',
        (x.e ->> 'rating')::numeric,
        (x.e #>> '{queue,thread_id}')::integer,
        x.e #>> '{queue,membership}',
        (x.e #>> '{queue,position}')::integer,
        (x.e #>> '{read_marker,read}')::boolean,
        r.read_at,
        CASE
            WHEN r.read_at IS NULL THEN NULL
            WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'iso') = r.read_at_text THEN 'iso'
            WHEN public.global_cbl_snapshot_read_at_text(r.read_at, 'pg') = r.read_at_text THEN 'pg'
        END,
        (x.e #>> '{read_marker,issue_id}')::integer,
        (x.e #>> '{exclusion,excluded}')::boolean,
        (x.e #>> '{exclusion,exclusion_id}')::integer
    FROM jsonb_array_elements(v_state) WITH ORDINALITY AS x(e, ordinal)
    CROSS JOIN LATERAL (
        SELECT
            x.e #>> '{read_marker,read_at}' AS read_at_text,
            (x.e #>> '{read_marker,read_at}')::timestamp with time zone AS read_at
    ) r;

    INSERT INTO public.global_cbl_personal_snapshot_state_dependencies
        (snapshot_id, state_ordinal, ordinal, issue_id)
    SELECT p_snapshot_id, x.ordinal, d.ordinal, (d.v #>> '{}')::integer
    FROM jsonb_array_elements(v_state) WITH ORDINALITY AS x(e, ordinal)
    CROSS JOIN LATERAL jsonb_array_elements(x.e -> 'dependencies')
        WITH ORDINALITY AS d(v, ordinal);

    SELECT COALESCE(jsonb_agg(
        x.e - 'is_checkpoint' - 'checkpoint_target_issue_ids' ORDER BY x.ordinal
    ), '[]'::jsonb)
    INTO v_sequence_stripped
    FROM jsonb_array_elements(v_sequence) WITH ORDINALITY AS x(e, ordinal);

    IF public.global_cbl_identity_sequence_json(p_snapshot_id)::text <> v_sequence_stripped::text THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: definition_identity_sequence does not fit the typed tables',
            p_snapshot_id;
    END IF;
    IF public.global_cbl_personal_state_json(p_snapshot_id)::text <> v_state::text THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: personal_state_json does not fit the typed tables',
            p_snapshot_id;
    END IF;
END;
$$;
-- 
-- Copies one migration snapshot. Checkpoint keys from a pre-removal writer
-- are accepted only as false / empty; anything else stops the copy.
CREATE OR REPLACE FUNCTION public.global_cbl_copy_migration_snapshot(p_snapshot_id integer)
    RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    v_doc jsonb;
    v_doc_stripped jsonb;
BEGIN
    SELECT s.snapshot_json INTO v_doc
    FROM public.global_cbl_migration_snapshots s
    WHERE s.id = p_snapshot_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'global CBL migration snapshot % does not exist', p_snapshot_id;
    END IF;
    IF jsonb_typeof(v_doc) IS DISTINCT FROM 'object'
        OR jsonb_typeof(v_doc -> 'entries') IS DISTINCT FROM 'array' THEN
        RAISE EXCEPTION 'global CBL migration snapshot %: snapshot_json must be an object with an entries array',
            p_snapshot_id;
    END IF;
    IF EXISTS (
        SELECT 1
        FROM jsonb_array_elements(v_doc -> 'entries') AS x(e)
        WHERE (x.e ? 'is_checkpoint'
            AND (x.e -> 'is_checkpoint') IS DISTINCT FROM 'false'::jsonb)
           OR (x.e ? 'checkpoint_target_issue_ids'
            AND x.e -> 'checkpoint_target_issue_ids' IS DISTINCT FROM '[]'::jsonb)
    ) THEN
        RAISE EXCEPTION 'global CBL migration snapshot %: checkpoint values are retired and must be empty',
            p_snapshot_id;
    END IF;

    INSERT INTO public.global_cbl_migration_snapshot_fields (
        snapshot_id, custom_cbl_list_id, user_id, name, description, mode,
        source_cbl_source_list_id, source_revision_sha, source_content_hash, entry_count
    )
    VALUES (
        p_snapshot_id,
        (v_doc ->> 'custom_cbl_list_id')::integer,
        (v_doc ->> 'user_id')::integer,
        v_doc ->> 'name',
        v_doc ->> 'description',
        v_doc ->> 'mode',
        (v_doc ->> 'source_cbl_source_list_id')::integer,
        v_doc ->> 'source_revision_sha',
        v_doc ->> 'source_content_hash',
        jsonb_array_length(v_doc -> 'entries')
    );

    INSERT INTO public.global_cbl_migration_snapshot_entries
        (snapshot_id, ordinal, "position", issue_id, gate)
    SELECT
        p_snapshot_id,
        x.ordinal,
        (x.e ->> 'position')::integer,
        (x.e ->> 'issue_id')::integer,
        x.e ->> 'gate'
    FROM jsonb_array_elements(v_doc -> 'entries') WITH ORDINALITY AS x(e, ordinal);

    SELECT jsonb_set(v_doc, '{entries}', COALESCE((
        SELECT jsonb_agg(
            x.e - 'is_checkpoint' - 'checkpoint_target_issue_ids' ORDER BY x.ordinal
        )
        FROM jsonb_array_elements(v_doc -> 'entries') WITH ORDINALITY AS x(e, ordinal)
    ), '[]'::jsonb))
    INTO v_doc_stripped;

    IF public.global_cbl_migration_snapshot_json(p_snapshot_id)::text <> v_doc_stripped::text THEN
        RAISE EXCEPTION 'global CBL migration snapshot %: snapshot_json does not fit the typed tables',
            p_snapshot_id;
    END IF;
END;
$$;
-- Create new checkpoint target tables and drop legacy columns

CREATE TABLE IF NOT EXISTS public.custom_cbl_entry_checkpoint_targets (
    entry_id integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT fk_entry FOREIGN KEY (entry_id) REFERENCES public.custom_cbl_entries(id) ON DELETE CASCADE,
    CONSTRAINT fk_issue FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE,
    PRIMARY KEY (entry_id, issue_id)
);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_entry_checkpoint_targets (
    definition_entry_id integer NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT fk_definition_entry FOREIGN KEY (definition_entry_id) REFERENCES public.global_cbl_definition_entries(id) ON DELETE CASCADE,
    CONSTRAINT fk_issue FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE,
    PRIMARY KEY (definition_entry_id, issue_id)
);

-- Backfill data from existing JSON columns
INSERT INTO public.custom_cbl_entry_checkpoint_targets (entry_id, issue_id)
SELECT id, (target.value)::integer
FROM public.custom_cbl_entries
CROSS JOIN LATERAL jsonb_array_elements(checkpoint_target_issue_ids) AS target(value);

INSERT INTO public.global_cbl_definition_entry_checkpoint_targets (definition_entry_id, issue_id)
SELECT id, (target.value)::integer
FROM public.global_cbl_definition_entries
CROSS JOIN LATERAL jsonb_array_elements(checkpoint_target_issue_ids) AS target(value);

-- Drop the legacy JSON columns
ALTER TABLE public.custom_cbl_entries DROP COLUMN checkpoint_target_issue_ids;
ALTER TABLE public.global_cbl_definition_entries DROP COLUMN checkpoint_target_issue_ids;