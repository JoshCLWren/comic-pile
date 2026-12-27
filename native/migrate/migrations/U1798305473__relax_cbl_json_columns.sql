-- #7661: let writers stop filling the retired CBL JSON columns.
--
-- This is the code-only step before the contract drop. The columns stay for
-- rollback and for the follow-up value-comparing drop migration, but new code
-- omits them, so they must accept NULL. Deploy runs this migration before the
-- new code; old code that still writes these columns keeps working.
ALTER TABLE public.catalog_commit_receipts
    ALTER COLUMN response_json DROP NOT NULL;

ALTER TABLE public.custom_cbl_replacement_snapshots
    ALTER COLUMN before_state_json DROP NOT NULL,
    ALTER COLUMN after_state_json DROP NOT NULL;

ALTER TABLE public.global_cbl_migration_snapshots
    ALTER COLUMN snapshot_json DROP NOT NULL;

ALTER TABLE public.global_cbl_personal_state_snapshots
    ALTER COLUMN definition_identity_sequence DROP NOT NULL,
    ALTER COLUMN definition_identity_sequence DROP DEFAULT,
    ALTER COLUMN personal_state_json DROP NOT NULL,
    ALTER COLUMN personal_state_json DROP DEFAULT;

-- New code omits the retired JSON columns, so an inserted snapshot can have
-- NULL JSON. The AFTER INSERT triggers then skip the JSON copy: the typed rows
-- hold the data. Old writers that still fill the JSON keep the strict copy.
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
    IF v_sequence IS NULL AND v_state IS NULL THEN
        RETURN;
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
    IF v_doc IS NULL THEN
        RETURN;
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
