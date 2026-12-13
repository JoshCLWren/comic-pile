-- #6743: durable reader history is append-only across every mutation path.
--
-- Removing a comic may change what the reader sees next; it must never erase
-- what the reader already did.  This migration adds an append-only journal and
-- triggers that copy durable rows before an application mutation can delete
-- them or detach their exact issue/thread identity (issue/thread cascade,
-- events.issue_id SET NULL, duplicate reconciliation, undo restoration, ...).
--
-- The journal deliberately has no foreign keys: archived facts must survive
-- deletion of the issue, thread, mapping or user they describe.
--
-- Durable history covered here: events (read/rate/roll activity), issues and
-- threads (identity), issue/series identity mappings, metadata corrections and
-- bulk read-operation items.  Ephemeral operational state (sessions,
-- snapshots, queue positions, exclusions, tag assignments, list membership)
-- is intentionally not archived; the events that describe past activity are.
--
-- Privileged maintenance boundary: normal application roles may read the
-- journal but never rewrite it.  Only a schema owner running an intentional
-- retention migration may set comic_pile.reader_history_maintenance = 'on' in
-- its transaction to update/delete journal rows.  TRUNCATE is not a row
-- operation and is intentionally outside this guard so disposable test
-- databases keep their existing cleanup.

CREATE TABLE public.reader_history_records (
    id bigserial PRIMARY KEY,
    source_table text NOT NULL,
    source_id bigint NOT NULL,
    operation text NOT NULL,
    reason text NOT NULL,
    user_id integer,
    thread_id integer,
    issue_id integer,
    issue_number character varying(50),
    event_type character varying(50),
    rating double precision,
    occurred_at timestamp with time zone,
    row_data jsonb NOT NULL,
    recorded_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT ck_reader_history_records_operation
        CHECK (operation = ANY (ARRAY['update'::text, 'delete'::text]))
);

CREATE INDEX ix_reader_history_records_issue
    ON public.reader_history_records (issue_id, occurred_at DESC)
    WHERE issue_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_thread
    ON public.reader_history_records (thread_id, occurred_at DESC)
    WHERE thread_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source
    ON public.reader_history_records (source_table, source_id);
CREATE INDEX ix_reader_history_records_user
    ON public.reader_history_records (user_id, recorded_at DESC);

-- Reader-friendly projection of archived activity events.  The underlying
-- journal remains the complete record (it also holds identity rows).
CREATE VIEW public.reader_history_events AS
SELECT id AS history_id,
       source_id AS event_id,
       operation,
       reason,
       user_id,
       thread_id,
       issue_id,
       issue_number,
       event_type,
       rating,
       occurred_at,
       row_data,
       recorded_at
FROM public.reader_history_records
WHERE source_table = 'events';

-- The journal is append-only even for a role that can normally write every
-- public table.  Tests exercise this guard through the ordinary DML role.
CREATE FUNCTION public.reader_history_records_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

CREATE TRIGGER tr_reader_history_records_immutable
BEFORE UPDATE OR DELETE ON public.reader_history_records
FOR EACH ROW EXECUTE FUNCTION public.reader_history_records_immutable();

-- SECURITY DEFINER so an application role never needs INSERT on the journal.
-- It only copies the pre-mutation row and always lets the original operation
-- continue; it never blocks a legitimate delete, correction or test cleanup.
CREATE FUNCTION public.archive_reader_history()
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

-- events: deleting a row (thread cascade, explicit cleanup, ...) or changing
-- any durable association/rating/provenance column.
CREATE TRIGGER tr_events_reader_history_delete
AFTER DELETE ON public.events
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

CREATE TRIGGER tr_events_reader_history_update
AFTER UPDATE OF issue_id, thread_id, rating, type, issue_number, user_id,
    timestamp, source_roll_event_id ON public.events
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

-- issue/thread identity before their cascades remove dependent rows.
CREATE TRIGGER tr_issues_reader_history
BEFORE DELETE ON public.issues
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

CREATE TRIGGER tr_threads_reader_history
BEFORE DELETE ON public.threads
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

-- Identity provenance and correction audit are durable too.
CREATE TRIGGER tr_issue_identity_mappings_reader_history
AFTER UPDATE OF issue_id OR DELETE ON public.issue_external_identity_mappings
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

CREATE TRIGGER tr_thread_series_mappings_reader_history
AFTER UPDATE OF thread_id OR DELETE ON public.thread_external_series_mappings
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

CREATE TRIGGER tr_issue_metadata_corrections_reader_history
AFTER DELETE ON public.issue_metadata_corrections
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

CREATE TRIGGER tr_issue_read_operation_items_reader_history
AFTER DELETE ON public.issue_read_operation_items
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

-- Application roles only read the journal; the SECURITY DEFINER trigger owns
-- writes.  Explicit maintenance migrations run as the schema owner.
REVOKE INSERT, UPDATE, DELETE, TRUNCATE
    ON public.reader_history_records FROM PUBLIC;
REVOKE USAGE, UPDATE ON SEQUENCE public.reader_history_records_id_seq FROM PUBLIC;
