-- #7651: copy the global reading list snapshots into the typed tables of
-- U1797826685.
--
-- The copy is strict. After it writes the typed rows, it rebuilds the JSON
-- with the read functions and compares the text with the stored JSON. Any
-- difference stops the copy with an error that names the snapshot. This
-- catches an unknown key, a missing key, a wrong value kind and an unknown
-- read_at text form. The stored JSON stays unchanged.
--
-- AFTER INSERT triggers copy every new snapshot row, so writers keep writing
-- the JSON columns and the typed tables follow (dual write). The backfill at
-- the end copies the rows that exist now and checks the counts.

-- Copies one personal snapshot. Stops with an error when the JSON does not
-- fit the typed tables.
CREATE FUNCTION public.global_cbl_copy_personal_state_snapshot(p_snapshot_id integer)
    RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    v_sequence jsonb;
    v_state jsonb;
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

    INSERT INTO public.global_cbl_personal_snapshot_copies
        (snapshot_id, sequence_entry_count, state_entry_count)
    VALUES (p_snapshot_id, jsonb_array_length(v_sequence), jsonb_array_length(v_state));

    INSERT INTO public.global_cbl_personal_snapshot_sequence_entries (
        snapshot_id, ordinal, "position", identity_key, external_issue_identity_id,
        issue_id, is_checkpoint, gate
    )
    SELECT
        p_snapshot_id,
        x.ordinal,
        (x.e ->> 'position')::integer,
        x.e ->> 'identity_key',
        (x.e ->> 'external_issue_identity_id')::integer,
        (x.e ->> 'issue_id')::integer,
        (x.e ->> 'is_checkpoint')::boolean,
        x.e ->> 'gate'
    FROM jsonb_array_elements(v_sequence) WITH ORDINALITY AS x(e, ordinal);

    INSERT INTO public.global_cbl_personal_snapshot_sequence_targets
        (snapshot_id, entry_ordinal, ordinal, issue_id)
    SELECT p_snapshot_id, x.ordinal, t.ordinal, (t.v #>> '{}')::integer
    FROM jsonb_array_elements(v_sequence) WITH ORDINALITY AS x(e, ordinal)
    CROSS JOIN LATERAL jsonb_array_elements(x.e -> 'checkpoint_target_issue_ids')
        WITH ORDINALITY AS t(v, ordinal);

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

    IF public.global_cbl_identity_sequence_json(p_snapshot_id)::text <> v_sequence::text THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: definition_identity_sequence does not fit the typed tables',
            p_snapshot_id;
    END IF;
    IF public.global_cbl_personal_state_json(p_snapshot_id)::text <> v_state::text THEN
        RAISE EXCEPTION 'global CBL personal snapshot %: personal_state_json does not fit the typed tables',
            p_snapshot_id;
    END IF;
END;
$$;

-- Copies one migration snapshot. Stops with an error when the JSON does not
-- fit the typed tables.
CREATE FUNCTION public.global_cbl_copy_migration_snapshot(p_snapshot_id integer)
    RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    v_doc jsonb;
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
        (snapshot_id, ordinal, "position", issue_id, is_checkpoint, gate)
    SELECT
        p_snapshot_id,
        x.ordinal,
        (x.e ->> 'position')::integer,
        (x.e ->> 'issue_id')::integer,
        (x.e ->> 'is_checkpoint')::boolean,
        x.e ->> 'gate'
    FROM jsonb_array_elements(v_doc -> 'entries') WITH ORDINALITY AS x(e, ordinal);

    INSERT INTO public.global_cbl_migration_snapshot_entry_targets
        (snapshot_id, entry_ordinal, ordinal, issue_id)
    SELECT p_snapshot_id, x.ordinal, t.ordinal, (t.v #>> '{}')::integer
    FROM jsonb_array_elements(v_doc -> 'entries') WITH ORDINALITY AS x(e, ordinal)
    CROSS JOIN LATERAL jsonb_array_elements(x.e -> 'checkpoint_target_issue_ids')
        WITH ORDINALITY AS t(v, ordinal);

    IF public.global_cbl_migration_snapshot_json(p_snapshot_id)::text <> v_doc::text THEN
        RAISE EXCEPTION 'global CBL migration snapshot %: snapshot_json does not fit the typed tables',
            p_snapshot_id;
    END IF;
END;
$$;

CREATE FUNCTION public.global_cbl_personal_state_snapshot_copy_trigger()
    RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    PERFORM public.global_cbl_copy_personal_state_snapshot(NEW.id);
    RETURN NULL;
END;
$$;

CREATE FUNCTION public.global_cbl_migration_snapshot_copy_trigger()
    RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    PERFORM public.global_cbl_copy_migration_snapshot(NEW.id);
    RETURN NULL;
END;
$$;

CREATE TRIGGER tr_global_cbl_personal_state_snapshots_copy
    AFTER INSERT ON public.global_cbl_personal_state_snapshots
    FOR EACH ROW EXECUTE FUNCTION public.global_cbl_personal_state_snapshot_copy_trigger();

CREATE TRIGGER tr_global_cbl_migration_snapshots_copy
    AFTER INSERT ON public.global_cbl_migration_snapshots
    FOR EACH ROW EXECUTE FUNCTION public.global_cbl_migration_snapshot_copy_trigger();

-- Backfill. Copies every existing snapshot, then checks that the typed row
-- counts equal the JSON element counts.
DO $$
DECLARE
    r record;
    v_personal integer := 0;
    v_migration integer := 0;
    v_json bigint;
    v_typed bigint;
BEGIN
    FOR r IN
        SELECT s.id FROM public.global_cbl_personal_state_snapshots s
        WHERE NOT EXISTS (
            SELECT 1 FROM public.global_cbl_personal_snapshot_copies c WHERE c.snapshot_id = s.id
        )
        ORDER BY s.id
    LOOP
        PERFORM public.global_cbl_copy_personal_state_snapshot(r.id);
        v_personal := v_personal + 1;
    END LOOP;
    FOR r IN
        SELECT s.id FROM public.global_cbl_migration_snapshots s
        WHERE NOT EXISTS (
            SELECT 1 FROM public.global_cbl_migration_snapshot_fields f WHERE f.snapshot_id = s.id
        )
        ORDER BY s.id
    LOOP
        PERFORM public.global_cbl_copy_migration_snapshot(r.id);
        v_migration := v_migration + 1;
    END LOOP;

    SELECT count(*) INTO v_json FROM public.global_cbl_personal_state_snapshots;
    SELECT count(*) INTO v_typed FROM public.global_cbl_personal_snapshot_copies;
    IF v_json <> v_typed THEN
        RAISE EXCEPTION 'personal snapshots: % JSON rows, % copies', v_json, v_typed;
    END IF;
    SELECT COALESCE(sum(jsonb_array_length(definition_identity_sequence)), 0) INTO v_json
    FROM public.global_cbl_personal_state_snapshots;
    SELECT count(*) INTO v_typed FROM public.global_cbl_personal_snapshot_sequence_entries;
    IF v_json <> v_typed THEN
        RAISE EXCEPTION 'personal sequence entries: % in JSON, % typed', v_json, v_typed;
    END IF;
    SELECT COALESCE(sum(jsonb_array_length(personal_state_json)), 0) INTO v_json
    FROM public.global_cbl_personal_state_snapshots;
    SELECT count(*) INTO v_typed FROM public.global_cbl_personal_snapshot_states;
    IF v_json <> v_typed THEN
        RAISE EXCEPTION 'personal states: % in JSON, % typed', v_json, v_typed;
    END IF;
    SELECT count(*) INTO v_json FROM public.global_cbl_migration_snapshots;
    SELECT count(*) INTO v_typed FROM public.global_cbl_migration_snapshot_fields;
    IF v_json <> v_typed THEN
        RAISE EXCEPTION 'migration snapshots: % JSON rows, % copies', v_json, v_typed;
    END IF;
    SELECT COALESCE(sum(jsonb_array_length(snapshot_json -> 'entries')), 0) INTO v_json
    FROM public.global_cbl_migration_snapshots;
    SELECT count(*) INTO v_typed FROM public.global_cbl_migration_snapshot_entries;
    IF v_json <> v_typed THEN
        RAISE EXCEPTION 'migration snapshot entries: % in JSON, % typed', v_json, v_typed;
    END IF;

    RAISE NOTICE 'global CBL snapshots copied: % personal, % migration', v_personal, v_migration;
END $$;
