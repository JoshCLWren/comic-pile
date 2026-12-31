-- #8310: Replace reader_history_records.source_id's polymorphic link
-- (source_table + source_id) with a preserving exclusive arc.
--
-- reader_history_records is V24's append-only audit journal: archived facts
-- must outlive the subjects they describe, so the source link must never
-- block or cascade a subject deletion.
--
-- This migration replaces the unconstrained polymorphic source_table/source_id
-- pair with one nullable foreign key column per source table. Exactly one of
-- those columns may be set (num_nonnulls <= 1: a live row links to at most one
-- subject). Every link uses ON DELETE SET NULL, so deleting a referenced
-- source subject keeps the audit row and drops only the dangling link. The
-- journal itself is not cascade-deleted and is not made undeletable-blocking.
--
-- Existing links are mapped set-wise from source_table/source_id. Links whose
-- target no longer exists (orphaned by purges or cascades) are nulled and
-- reported below; nothing is erased or reinterpreted.
--
-- The archive triggers that fire when a source subject is deleted move from
-- AFTER DELETE to BEFORE DELETE: with the new foreign keys, an AFTER DELETE
-- trigger would insert a link to a row that no longer exists.

LOCK TABLE public.reader_history_records IN SHARE ROW EXCLUSIVE MODE;

ALTER TABLE public.reader_history_records
    ADD COLUMN source_events_id integer,
    ADD COLUMN source_issues_id integer,
    ADD COLUMN source_threads_id integer,
    ADD COLUMN source_issue_external_identity_mappings_id integer,
    ADD COLUMN source_thread_external_series_mappings_id integer,
    ADD COLUMN source_issue_metadata_corrections_id integer,
    ADD COLUMN source_issue_read_operation_items_id bigint;

-- Map each existing link onto the matching arc column while its target still
-- exists. Links whose subject is already gone stay NULL and are counted below.
-- Maintenance mode is required because the journal is append-only outside it.
DO $$
DECLARE
    orphans_events bigint;
    orphans_issues bigint;
    orphans_threads bigint;
    orphans_issue_mappings bigint;
    orphans_thread_mappings bigint;
    orphans_metadata_corrections bigint;
    orphans_read_operation_items bigint;
    total_orphans bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);

    UPDATE public.reader_history_records r
    SET source_events_id = r.source_id
    WHERE r.source_table = 'events'
      AND EXISTS (SELECT 1 FROM public.events e WHERE e.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_issues_id = r.source_id
    WHERE r.source_table = 'issues'
      AND EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_threads_id = r.source_id
    WHERE r.source_table = 'threads'
      AND EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_issue_external_identity_mappings_id = r.source_id
    WHERE r.source_table = 'issue_external_identity_mappings'
      AND EXISTS (SELECT 1 FROM public.issue_external_identity_mappings m WHERE m.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_thread_external_series_mappings_id = r.source_id
    WHERE r.source_table = 'thread_external_series_mappings'
      AND EXISTS (SELECT 1 FROM public.thread_external_series_mappings m WHERE m.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_issue_metadata_corrections_id = r.source_id
    WHERE r.source_table = 'issue_metadata_corrections'
      AND EXISTS (SELECT 1 FROM public.issue_metadata_corrections c WHERE c.id = r.source_id);
    UPDATE public.reader_history_records r
    SET source_issue_read_operation_items_id = r.source_id
    WHERE r.source_table = 'issue_read_operation_items'
      AND EXISTS (SELECT 1 FROM public.issue_read_operation_items i WHERE i.id = r.source_id);

    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);

    SELECT count(*) INTO orphans_events
    FROM public.reader_history_records r
    WHERE r.source_table = 'events' AND r.source_events_id IS NULL;
    SELECT count(*) INTO orphans_issues
    FROM public.reader_history_records r
    WHERE r.source_table = 'issues' AND r.source_issues_id IS NULL;
    SELECT count(*) INTO orphans_threads
    FROM public.reader_history_records r
    WHERE r.source_table = 'threads' AND r.source_threads_id IS NULL;
    SELECT count(*) INTO orphans_issue_mappings
    FROM public.reader_history_records r
    WHERE r.source_table = 'issue_external_identity_mappings' AND r.source_issue_external_identity_mappings_id IS NULL;
    SELECT count(*) INTO orphans_thread_mappings
    FROM public.reader_history_records r
    WHERE r.source_table = 'thread_external_series_mappings' AND r.source_thread_external_series_mappings_id IS NULL;
    SELECT count(*) INTO orphans_metadata_corrections
    FROM public.reader_history_records r
    WHERE r.source_table = 'issue_metadata_corrections' AND r.source_issue_metadata_corrections_id IS NULL;
    SELECT count(*) INTO orphans_read_operation_items
    FROM public.reader_history_records r
    WHERE r.source_table = 'issue_read_operation_items' AND r.source_issue_read_operation_items_id IS NULL;

    SELECT count(*) INTO total_orphans
    FROM public.reader_history_records r
    WHERE r.source_id IS NOT NULL
      AND num_nonnulls(
          r.source_events_id, r.source_issues_id, r.source_threads_id,
          r.source_issue_external_identity_mappings_id,
          r.source_thread_external_series_mappings_id,
          r.source_issue_metadata_corrections_id,
          r.source_issue_read_operation_items_id) = 0;

    RAISE NOTICE 'reader_history_records source arc backfill: % orphan link(s) (events %, issues %, threads %, issue_mappings %, thread_mappings %, metadata_corrections %, read_operation_items %); orphan links were nulled, not erased or reinterpreted',
        total_orphans, orphans_events, orphans_issues, orphans_threads,
        orphans_issue_mappings, orphans_thread_mappings, orphans_metadata_corrections,
        orphans_read_operation_items;
END
$$;

ALTER TABLE public.reader_history_records
    ADD CONSTRAINT reader_history_records_source_events_id_fkey
        FOREIGN KEY (source_events_id) REFERENCES public.events(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_issues_id_fkey
        FOREIGN KEY (source_issues_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_threads_id_fkey
        FOREIGN KEY (source_threads_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_issue_external_identity_mappings_id_fkey
        FOREIGN KEY (source_issue_external_identity_mappings_id)
        REFERENCES public.issue_external_identity_mappings(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_thread_external_series_mappings_id_fkey
        FOREIGN KEY (source_thread_external_series_mappings_id)
        REFERENCES public.thread_external_series_mappings(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_issue_metadata_corrections_id_fkey
        FOREIGN KEY (source_issue_metadata_corrections_id)
        REFERENCES public.issue_metadata_corrections(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_records_source_issue_read_operation_items_id_fkey
        FOREIGN KEY (source_issue_read_operation_items_id)
        REFERENCES public.issue_read_operation_items(id) ON DELETE SET NULL,
    ADD CONSTRAINT ck_reader_history_records_source_arc_exclusive
        CHECK (num_nonnulls(
            source_events_id, source_issues_id, source_threads_id,
            source_issue_external_identity_mappings_id,
            source_thread_external_series_mappings_id,
            source_issue_metadata_corrections_id,
            source_issue_read_operation_items_id) <= 1);

CREATE INDEX ix_reader_history_records_source_events_id_fk
    ON public.reader_history_records(source_events_id);
CREATE INDEX ix_reader_history_records_source_issues_id_fk
    ON public.reader_history_records(source_issues_id);
CREATE INDEX ix_reader_history_records_source_threads_id_fk
    ON public.reader_history_records(source_threads_id);
CREATE INDEX ix_reader_history_records_source_issue_external_identity_mappings_id_fk
    ON public.reader_history_records(source_issue_external_identity_mappings_id);
CREATE INDEX ix_reader_history_records_source_thread_external_series_mappings_id_fk
    ON public.reader_history_records(source_thread_external_series_mappings_id);
CREATE INDEX ix_reader_history_records_source_issue_metadata_corrections_id_fk
    ON public.reader_history_records(source_issue_metadata_corrections_id);
CREATE INDEX ix_reader_history_records_source_issue_read_operation_items_id_fk
    ON public.reader_history_records(source_issue_read_operation_items_id);

-- The journal is append-only outside maintenance mode. Link columns may only
-- move from a value to NULL (the ON DELETE SET NULL foreign keys perform
-- exactly that update when a referenced subject is deleted) when every other
-- column is unchanged. The trigger cannot tell an FK-driven nullification
-- apart from ordinary DML, so direct link-column nulling is not separately
-- rejected here; in production it is blocked because INSERT/UPDATE/DELETE on
-- this journal are revoked from PUBLIC. The maintenance setting still
-- permits intentional retention migrations.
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

    IF TG_OP = 'UPDATE'
       AND NEW.id = OLD.id
       AND NEW.operation = OLD.operation
       AND NEW.reason = OLD.reason
       AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
       AND NEW.event_type IS NOT DISTINCT FROM OLD.event_type
       AND NEW.rating IS NOT DISTINCT FROM OLD.rating
       AND NEW.occurred_at IS NOT DISTINCT FROM OLD.occurred_at
       AND NEW.recorded_at = OLD.recorded_at
       AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id
            OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id
            OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id
            OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.source_events_id IS NOT DISTINCT FROM OLD.source_events_id
            OR (OLD.source_events_id IS NOT NULL AND NEW.source_events_id IS NULL))
       AND (NEW.source_issues_id IS NOT DISTINCT FROM OLD.source_issues_id
            OR (OLD.source_issues_id IS NOT NULL AND NEW.source_issues_id IS NULL))
       AND (NEW.source_threads_id IS NOT DISTINCT FROM OLD.source_threads_id
            OR (OLD.source_threads_id IS NOT NULL AND NEW.source_threads_id IS NULL))
       AND (NEW.source_issue_external_identity_mappings_id
            IS NOT DISTINCT FROM OLD.source_issue_external_identity_mappings_id
            OR (OLD.source_issue_external_identity_mappings_id IS NOT NULL
                AND NEW.source_issue_external_identity_mappings_id IS NULL))
       AND (NEW.source_thread_external_series_mappings_id
            IS NOT DISTINCT FROM OLD.source_thread_external_series_mappings_id
            OR (OLD.source_thread_external_series_mappings_id IS NOT NULL
                AND NEW.source_thread_external_series_mappings_id IS NULL))
       AND (NEW.source_issue_metadata_corrections_id
            IS NOT DISTINCT FROM OLD.source_issue_metadata_corrections_id
            OR (OLD.source_issue_metadata_corrections_id IS NOT NULL
                AND NEW.source_issue_metadata_corrections_id IS NULL))
       AND (NEW.source_issue_read_operation_items_id
            IS NOT DISTINCT FROM OLD.source_issue_read_operation_items_id
            OR (OLD.source_issue_read_operation_items_id IS NOT NULL
                AND NEW.source_issue_read_operation_items_id IS NULL))
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

-- Archive the pre-mutation row of a source subject into the journal, writing
-- the link into the arc column that matches the source table. ON DELETE SET
-- NULL on the foreign keys then keeps the row and drops only the link when the
-- source subject is removed.  The function never reads source_table/source_id:
-- those columns were replaced by the arc columns.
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
    v_history_id bigint;
BEGIN
    -- A sanctioned account purge (#7618) removes the account's rows without a copy.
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

    IF v_user_id IS NULL AND v_thread_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id FROM public.threads t WHERE t.id = v_thread_id;
    END IF;
    IF v_user_id IS NULL AND v_issue_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id
        FROM public.issues i
        JOIN public.threads t ON t.id = i.thread_id
        WHERE i.id = v_issue_id;
    END IF;

    -- The denormalized FK links (user_id/thread_id/issue_id) are ON DELETE SET
    -- NULL and their targets may be mid-cascade or already gone when this
    -- trigger fires (e.g. a cascaded event delete during an issue deletion).
    -- Keep a link only when its target still exists; the typed arc columns
    -- preserve the source identity regardless.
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
        source_events_id, source_issues_id, source_threads_id,
        source_issue_external_identity_mappings_id,
        source_thread_external_series_mappings_id,
        source_issue_metadata_corrections_id,
        source_issue_read_operation_items_id,
        operation, reason, user_id, thread_id, issue_id, issue_number,
        event_type, rating, occurred_at
    ) VALUES (
        CASE WHEN TG_TABLE_NAME = 'events' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'issues' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'threads' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'issue_external_identity_mappings' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'thread_external_series_mappings' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'issue_metadata_corrections' THEN (old_data ->> 'id')::integer END,
        CASE WHEN TG_TABLE_NAME = 'issue_read_operation_items' THEN (old_data ->> 'id')::bigint END,
        v_operation, v_reason, v_user_id, v_thread_id, v_issue_id, v_issue_number,
        v_event_type, v_rating, v_occurred_at
    ) RETURNING id INTO v_history_id;

    PERFORM public.reader_history_archive_typed(
        v_history_id, TG_TABLE_NAME, v_reason, now(), old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END;
$$;

-- Subject-deletion archive triggers run BEFORE DELETE so the archive insert's
-- link is validated while the subject row still exists; ON DELETE SET NULL
-- then drops only the link.  Subject updates stay AFTER: the subject survives,
-- so its link stays valid.
DROP TRIGGER IF EXISTS tr_events_reader_history_delete ON public.events;
CREATE TRIGGER tr_events_reader_history_delete
    BEFORE DELETE ON public.events
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_issues_reader_history ON public.issues;
CREATE TRIGGER tr_issues_reader_history
    BEFORE DELETE ON public.issues
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_threads_reader_history ON public.threads;
CREATE TRIGGER tr_threads_reader_history
    BEFORE DELETE ON public.threads
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_issue_identity_mappings_reader_history ON public.issue_external_identity_mappings;
CREATE TRIGGER tr_issue_identity_mappings_reader_history_update
    AFTER UPDATE OF issue_id ON public.issue_external_identity_mappings
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();
CREATE TRIGGER tr_issue_identity_mappings_reader_history_delete
    BEFORE DELETE ON public.issue_external_identity_mappings
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_thread_series_mappings_reader_history ON public.thread_external_series_mappings;
CREATE TRIGGER tr_thread_series_mappings_reader_history_update
    AFTER UPDATE OF thread_id ON public.thread_external_series_mappings
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();
CREATE TRIGGER tr_thread_series_mappings_reader_history_delete
    BEFORE DELETE ON public.thread_external_series_mappings
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_issue_metadata_corrections_reader_history ON public.issue_metadata_corrections;
CREATE TRIGGER tr_issue_metadata_corrections_reader_history_delete
    BEFORE DELETE ON public.issue_metadata_corrections
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

DROP TRIGGER IF EXISTS tr_issue_read_operation_items_reader_history ON public.issue_read_operation_items;
CREATE TRIGGER tr_issue_read_operation_items_reader_history_delete
    BEFORE DELETE ON public.issue_read_operation_items
    FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

-- The events projection keys off the typed events archive, which holds one row
-- per archived event history record.  The inner join already isolates events,
-- so no source-link filter is needed: source links are nulled when their
-- subject is deleted, and the archive rows (and the projection) must survive.
DROP VIEW IF EXISTS public.reader_history_events;
CREATE VIEW public.reader_history_events AS
SELECT r.id AS history_id,
       e.id::bigint AS event_id,
       r.operation,
       e.reason,
       e.user_id,
       e.thread_id,
       e.issue_id,
       e.issue_number,
       e.type AS event_type,
       e.rating,
       e."timestamp" AS occurred_at,
       e.archived_at AS recorded_at
FROM public.reader_history_records AS r
JOIN public.reader_history_events_archive AS e
  ON e.history_record_id = r.id;

-- The polymorphic link columns are replaced by the constrained arc columns
-- above. Dropping source_id also removes its legacy: #7598 comment; row_data
-- was already dropped by U1798310288 and the typed archive tables preserve
-- the archived identity.  The old source index is dropped with its columns.
ALTER TABLE public.reader_history_records
    DROP COLUMN source_table,
    DROP COLUMN source_id;

COMMENT ON COLUMN public.reader_history_records.source_events_id IS
    'Exclusive-arc link to events(id); ON DELETE SET NULL keeps the audit row when the event is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_issues_id IS
    'Exclusive-arc link to issues(id); ON DELETE SET NULL keeps the audit row when the issue is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_threads_id IS
    'Exclusive-arc link to threads(id); ON DELETE SET NULL keeps the audit row when the thread is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_issue_external_identity_mappings_id IS
    'Exclusive-arc link to issue_external_identity_mappings(id); ON DELETE SET NULL keeps the audit row when the mapping is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_thread_external_series_mappings_id IS
    'Exclusive-arc link to thread_external_series_mappings(id); ON DELETE SET NULL keeps the audit row when the mapping is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_issue_metadata_corrections_id IS
    'Exclusive-arc link to issue_metadata_corrections(id); ON DELETE SET NULL keeps the audit row when the correction is deleted.';
COMMENT ON COLUMN public.reader_history_records.source_issue_read_operation_items_id IS
    'Exclusive-arc link to issue_read_operation_items(id); ON DELETE SET NULL keeps the audit row when the read-operation item is deleted.';
