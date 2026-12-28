-- #7598: reader_history_records.user_id/thread_id/issue_id are real foreign
-- keys. This is an append-only audit journal (V24): history must survive
-- deletion of the subject, so these links use ON DELETE SET NULL. The row is
-- preserved; only the dangling link is dropped.
--
-- The immutable trigger (V24) blocks all UPDATEs except maintenance mode.
-- ON DELETE SET NULL is an UPDATE performed by the FK action, so the trigger
-- must permit link columns to move from a value to NULL when every other
-- column is unchanged. The trigger cannot tell an FK-driven nullification
-- apart from ordinary DML, so direct link-column nulling is not separately
-- rejected; in production it is blocked because INSERT/UPDATE/DELETE on this
-- journal are revoked from PUBLIC (see the function comment below).
--

-- tracked separately; this migration does not claim that column.
LOCK TABLE public.reader_history_records IN SHARE ROW EXCLUSIVE MODE;

-- Subjects removed without a purge are expected: the archive holds those rows
-- by design. Their links become NULL, which is what ON DELETE SET NULL does
-- from now on, and the deployment reports how many links were nullified.
-- source_id and row_data keep the old ids.
DO $$
DECLARE
    unlinked_users bigint;
    unlinked_threads bigint;
    unlinked_issues bigint;
BEGIN
    -- Null dangling links and keep the audit rows, matching ON DELETE SET NULL.
    -- All three link columns are nulled inside maintenance mode so the
    -- immutable trigger permits it.
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_records r
    SET user_id = NULL
    WHERE r.user_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = r.user_id);
    GET DIAGNOSTICS unlinked_users = ROW_COUNT;
    UPDATE public.reader_history_records r
    SET thread_id = NULL
    WHERE r.thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    GET DIAGNOSTICS unlinked_threads = ROW_COUNT;
    UPDATE public.reader_history_records r
    SET issue_id = NULL
    WHERE r.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.issue_id);
    GET DIAGNOSTICS unlinked_issues = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);

    RAISE NOTICE 'reader_history_records unlinked: % user_id, % thread_id, % issue_id',
        unlinked_users, unlinked_threads, unlinked_issues;
END
$$;

CREATE OR REPLACE FUNCTION public.reader_history_records_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    -- A sanctioned account purge (#7618) removes the account's rows. The
    -- nested IF keeps the function call out of the UPDATE path.
    IF TG_OP = 'DELETE' THEN
        IF public.account_purge_active() THEN
            RETURN OLD;
        END IF;
    END IF;

    -- Link columns may only move from a value to NULL, and only when every
    -- other column is unchanged. This narrow allowance is required: ON DELETE
    -- SET NULL foreign keys on user_id/thread_id/issue_id perform exactly such
    -- updates when a referenced subject is deleted, and the trigger cannot tell
    -- an FK-driven nullification apart from ordinary DML. Direct link-column
    -- nulling is therefore not separately rejected by the trigger; in production
    -- it is blocked because INSERT/UPDATE/DELETE on this journal are revoked
    -- from PUBLIC (the SECURITY DEFINER archive triggers and purge_account are
    -- the only writers). The maintenance setting still permits intentional
    -- retention migrations.
    IF TG_OP = 'UPDATE'
       AND NEW.id = OLD.id
       AND NEW.source_table = OLD.source_table
       AND NEW.source_id = OLD.source_id
       AND NEW.operation = OLD.operation
       AND NEW.reason = OLD.reason
       AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
       AND NEW.event_type IS NOT DISTINCT FROM OLD.event_type
       AND NEW.rating IS NOT DISTINCT FROM OLD.rating
       AND NEW.occurred_at IS NOT DISTINCT FROM OLD.occurred_at
       AND NEW.row_data = OLD.row_data
       AND NEW.recorded_at = OLD.recorded_at
       AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id
            OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id
            OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id
            OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

ALTER TABLE public.reader_history_records
    ADD CONSTRAINT reader_history_records_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_id_fkey
        FOREIGN KEY (source_id) REFERENCES public.cbl_sources(id);

CREATE INDEX ix_reader_history_records_user_id_fk
    ON public.reader_history_records(user_id);
CREATE INDEX ix_reader_history_records_thread_id_fk
    ON public.reader_history_records(thread_id);
CREATE INDEX ix_reader_history_records_issue_id_fk
    ON public.reader_history_records(issue_id);

COMMENT ON COLUMN public.reader_history_records.user_id IS NULL;
COMMENT ON COLUMN public.reader_history_records.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_records.issue_id IS NULL;

-- The archive trigger (V24) runs during deletions/cascades.  When a parent row
-- is being deleted in the same command, its id may no longer be visible to an
-- FK check, and ON DELETE SET NULL would also null a link we just archived.
-- Keep the denormalized FK link only when the target still exists; source_id
-- and row_data always preserve the full identity.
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

    -- The denormalized FK links are ON DELETE SET NULL and the targets may be
    -- mid-cascade / already gone.  Keep a link only when its target exists;
    -- source_id and row_data preserve the identity regardless.
    IF v_user_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = v_user_id) THEN
        v_user_id := NULL;
    END IF;
    IF v_thread_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = v_thread_id) THEN
        v_thread_id := NULL;
    END IF;
    IF v_issue_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = v_issue_id) THEN
        v_issue_id := NULL;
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

-- purge_account (U1798260672) with one change: it removes the history rows
-- before it removes the rows that they point to. CREATE OR REPLACE keeps the
-- earlier REVOKE.
CREATE OR REPLACE FUNCTION public.purge_account(p_user_id integer, p_reason text)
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
    v_purge_id bigint;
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

    INSERT INTO public.account_purges (reason) VALUES (p_reason)
    RETURNING id INTO v_purge_id;
    PERFORM set_config('comic_pile.account_purge', 'on', true);

    SELECT COALESCE(array_agg(t.id), '{}') INTO v_thread_ids
    FROM public.threads t WHERE t.user_id = p_user_id;
    SELECT COALESCE(array_agg(i.id), '{}') INTO v_issue_ids
    FROM public.issues i WHERE i.thread_id = ANY (v_thread_ids);

    -- History rows go before their threads and comics. ON DELETE SET NULL
    -- would otherwise drop the links that find them.
    DELETE FROM public.reader_history_records r
    WHERE r.user_id = p_user_id
       OR r.thread_id = ANY (v_thread_ids)
       OR r.issue_id = ANY (v_issue_ids);
    GET DIAGNOSTICS v_history = ROW_COUNT;

    -- These references do not cascade from users, so they go first.
    DELETE FROM public.issue_duplicate_reconciliations WHERE user_id = p_user_id;
    DELETE FROM public.reading_orders WHERE user_id = p_user_id;
    DELETE FROM public.performance_metrics WHERE user_id = p_user_id;
    DELETE FROM public.global_cbl_definitions WHERE authority_user_id = p_user_id;
    DELETE FROM public.threads WHERE user_id = p_user_id;
    GET DIAGNOSTICS v_threads = ROW_COUNT;
    DELETE FROM public.users WHERE id = p_user_id;

    UPDATE public.account_purges
    SET history_rows_removed = v_history
    WHERE id = v_purge_id;
    PERFORM set_config('comic_pile.account_purge', '', true);

    RETURN jsonb_build_object(
        'user_id', p_user_id,
        'threads_removed', v_threads,
        'history_rows_removed', v_history
    );
END;
$$;

