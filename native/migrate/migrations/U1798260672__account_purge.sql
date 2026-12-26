-- #7618: a sanctioned account purge.
--
-- Deleting an account copies its reader history into the append-only
-- reader_history_records, and the immutable CBL snapshots block the delete.
-- purge_account(user_id, reason) is the one path past both guards. It writes
-- an audit row for its own transaction and sets a transaction-local setting.
-- The guards trust the setting only when that audit row exists. The audit
-- table and the function are closed to PUBLIC, so the setting alone opens
-- nothing. Retention rules: docs/DATABASE_DEFAULTS_ADR.md, R5 and R6.

CREATE TABLE public.account_purges (
    id bigserial PRIMARY KEY,
    user_id integer NOT NULL,
    reason text NOT NULL CHECK (btrim(reason) <> ''),
    transaction_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    history_rows_removed integer NOT NULL DEFAULT 0,
    purged_at timestamp with time zone NOT NULL DEFAULT now()
);

COMMENT ON TABLE public.account_purges IS
    'Audit of purge_account calls. Holds no reader data. Kept indefinitely (R5).';

REVOKE ALL ON TABLE public.account_purges FROM PUBLIC;
REVOKE ALL ON SEQUENCE public.account_purges_id_seq FROM PUBLIC;

-- True only inside purge_account: the setting names a user and this
-- transaction holds the audit row for that user.
CREATE FUNCTION public.account_purge_active()
RETURNS boolean
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_setting text := current_setting('comic_pile.account_purge', true);
BEGIN
    IF v_setting IS NULL OR v_setting !~ '^[0-9]+$' THEN
        RETURN false;
    END IF;
    RETURN EXISTS (
        SELECT 1
        FROM public.account_purges p
        WHERE p.user_id = v_setting::integer
          AND p.transaction_id = pg_current_xact_id()
    );
END;
$$;

CREATE OR REPLACE FUNCTION public.reader_history_records_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    IF TG_OP = 'DELETE' AND public.account_purge_active() THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE OR REPLACE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF TG_OP = 'DELETE' AND (
        current_setting('comic_pile.cbl_snapshot_maintenance', true) = 'on'
        OR public.account_purge_active()
    ) THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'global_cbl_personal_state_snapshots are immutable';
END;
$$;

CREATE OR REPLACE FUNCTION public.archive_reader_history()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    old_data jsonb := to_jsonb(OLD);
    new_data jsonb;
    v_operation text := lower(TG_OP);
    v_reason text;
    v_user_id integer;
    v_thread_id integer;
    v_issue_id integer;
    v_issue_number character varying(50);
    v_event_type character varying(50);
    v_rating double precision;
    v_occurred_at timestamp with time zone;
BEGIN
    -- A sanctioned account purge removes the account's rows without a copy.
    IF public.account_purge_active() THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    IF TG_OP = 'UPDATE' THEN
        new_data := to_jsonb(NEW);
    END IF;

    -- Receipt/context updates and other non-historical edits are not archived.
    -- Compare JSON values so this generic function never resolves a column
    -- that the current trigger table does not have.
    IF TG_TABLE_NAME = 'events' AND TG_OP = 'UPDATE' AND
       (old_data -> 'issue_id', old_data -> 'thread_id', old_data -> 'rating',
        old_data -> 'type', old_data -> 'issue_number', old_data -> 'user_id',
        old_data -> 'timestamp', old_data -> 'source_roll_event_id')
       IS NOT DISTINCT FROM
       (new_data -> 'issue_id', new_data -> 'thread_id', new_data -> 'rating',
        new_data -> 'type', new_data -> 'issue_number', new_data -> 'user_id',
        new_data -> 'timestamp', new_data -> 'source_roll_event_id')
    THEN
        RETURN NEW;
    END IF;

    v_user_id := (old_data ->> 'user_id')::integer;
    v_thread_id := (old_data ->> 'thread_id')::integer;
    v_issue_id := (old_data ->> 'issue_id')::integer;
    v_issue_number := old_data ->> 'issue_number';
    v_event_type := old_data ->> 'type';
    v_rating := (old_data ->> 'rating')::double precision;
    v_occurred_at := COALESCE(
        (old_data ->> 'timestamp')::timestamp with time zone,
        (old_data ->> 'read_at')::timestamp with time zone,
        (old_data ->> 'created_at')::timestamp with time zone,
        (old_data ->> 'updated_at')::timestamp with time zone,
        now());

    IF TG_TABLE_NAME = 'events' THEN
        v_reason := CASE
            WHEN TG_OP = 'DELETE' THEN 'event_deleted'
            WHEN OLD.issue_id IS DISTINCT FROM NEW.issue_id THEN 'event_issue_reassociated'
            WHEN OLD.thread_id IS DISTINCT FROM NEW.thread_id THEN 'event_thread_reassociated'
            WHEN OLD.rating IS DISTINCT FROM NEW.rating THEN 'event_rating_changed'
            WHEN OLD.type IS DISTINCT FROM NEW.type THEN 'event_type_changed'
            WHEN OLD.issue_number IS DISTINCT FROM NEW.issue_number THEN 'event_issue_number_cleared'
            WHEN OLD.source_roll_event_id IS DISTINCT FROM NEW.source_roll_event_id THEN 'event_provenance_changed'
            ELSE 'event_identity_changed'
        END;
    ELSIF TG_TABLE_NAME = 'issues' THEN
        v_reason := 'issue_deleted';
        v_issue_id := OLD.id;
        v_issue_number := OLD.issue_number;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.read_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'threads' THEN
        v_reason := 'thread_deleted';
        v_thread_id := OLD.id;
        v_issue_id := NULL;
        v_issue_number := NULL;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.last_activity_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'issue_external_identity_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'issue_identity_mapping_deleted'
            ELSE 'issue_identity_mapping_reassociated' END;
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'thread_external_series_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'thread_series_mapping_deleted'
            ELSE 'thread_series_mapping_reassociated' END;
        v_thread_id := OLD.thread_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'issue_metadata_corrections' THEN
        v_reason := 'issue_metadata_correction_deleted';
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.created_at;
    ELSIF TG_TABLE_NAME = 'issue_read_operation_items' THEN
        v_reason := 'issue_read_operation_item_deleted';
        v_issue_id := OLD.issue_id;
        v_thread_id := OLD.thread_id;
        v_issue_number := OLD.issue_number;
        v_occurred_at := now();
    ELSE
        v_reason := TG_TABLE_NAME || '_' || v_operation;
    END IF;

    -- Thread rows may already be gone during a cascade; keep the archive
    -- insert best-effort for this denormalized owner hint only.
    IF v_user_id IS NULL AND v_thread_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id FROM public.threads t WHERE t.id = v_thread_id;
    END IF;
    IF v_user_id IS NULL AND v_issue_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id
        FROM public.issues i
        JOIN public.threads t ON t.id = i.thread_id
        WHERE i.id = v_issue_id;
    END IF;

    INSERT INTO public.reader_history_records (
        source_table, source_id, operation, reason, user_id, thread_id,
        issue_id, issue_number, event_type, rating, occurred_at, row_data
    ) VALUES (
        TG_TABLE_NAME, (old_data ->> 'id')::bigint, v_operation, v_reason,
        v_user_id, v_thread_id, v_issue_id, v_issue_number, v_event_type,
        v_rating, v_occurred_at, old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END;
$$;

-- Removes one account and its private rows without an archive copy.
CREATE FUNCTION public.purge_account(p_user_id integer, p_reason text)
RETURNS jsonb
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    v_thread_ids integer[];
    v_issue_ids integer[];
    v_threads integer;
    v_history integer;
BEGIN
    IF p_reason IS NULL OR btrim(p_reason) = '' THEN
        RAISE EXCEPTION 'purge_account needs a reason' USING ERRCODE = 'invalid_parameter_value';
    END IF;
    IF NOT EXISTS (SELECT 1 FROM public.users WHERE id = p_user_id) THEN
        RAISE EXCEPTION 'purge_account: user % does not exist', p_user_id
            USING ERRCODE = 'no_data_found';
    END IF;
    -- A shared definition that other readers adopted is not private data.
    IF EXISTS (
        SELECT 1
        FROM public.global_cbl_definitions d
        JOIN public.global_cbl_definition_adoptions a ON a.definition_id = d.id
        WHERE d.authority_user_id = p_user_id AND a.user_id <> p_user_id
    ) THEN
        RAISE EXCEPTION 'purge_account: user % authors a definition that other readers adopted', p_user_id
            USING ERRCODE = 'restrict_violation';
    END IF;

    INSERT INTO public.account_purges (user_id, reason) VALUES (p_user_id, p_reason);
    PERFORM set_config('comic_pile.account_purge', p_user_id::text, true);

    SELECT COALESCE(array_agg(t.id), '{}') INTO v_thread_ids
    FROM public.threads t WHERE t.user_id = p_user_id;
    SELECT COALESCE(array_agg(i.id), '{}') INTO v_issue_ids
    FROM public.issues i WHERE i.thread_id = ANY (v_thread_ids);

    -- These references do not cascade from users, so they go first.
    DELETE FROM public.issue_duplicate_reconciliations WHERE user_id = p_user_id;
    DELETE FROM public.reading_orders WHERE user_id = p_user_id;
    DELETE FROM public.performance_metrics WHERE user_id = p_user_id;
    DELETE FROM public.global_cbl_definitions WHERE authority_user_id = p_user_id;
    DELETE FROM public.threads WHERE user_id = p_user_id;
    GET DIAGNOSTICS v_threads = ROW_COUNT;
    DELETE FROM public.users WHERE id = p_user_id;

    DELETE FROM public.reader_history_records r
    WHERE r.user_id = p_user_id
       OR r.thread_id = ANY (v_thread_ids)
       OR r.issue_id = ANY (v_issue_ids);
    GET DIAGNOSTICS v_history = ROW_COUNT;

    UPDATE public.account_purges
    SET history_rows_removed = v_history
    WHERE user_id = p_user_id AND transaction_id = pg_current_xact_id();
    PERFORM set_config('comic_pile.account_purge', '', true);

    RETURN jsonb_build_object(
        'user_id', p_user_id,
        'threads_removed', v_threads,
        'history_rows_removed', v_history
    );
END;
$$;

REVOKE ALL ON FUNCTION public.purge_account(integer, text) FROM PUBLIC;
