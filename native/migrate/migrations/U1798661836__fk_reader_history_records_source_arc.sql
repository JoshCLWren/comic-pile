-- #8310 (part of #7598): replace the unconstrained polymorphic
-- reader_history_records.source_table/source_id live link with a real
-- exclusive arc while preserving the append-only journal (V24).
--
-- Assessed source semantics (not guessed). archive_reader_history() writes
-- source_table = TG_TABLE_NAME and source_id = the deleted/changed row's id
-- for exactly these seven trigger-attached tables, and no other writer exists
-- (INSERT/UPDATE/DELETE on the journal are revoked from PUBLIC; the
-- SECURITY DEFINER archive triggers and purge_account are the only writers):
--
--   source_table                        arc column
--   ----------------------------------  ----------------------------------
--   issues                              source_issue_id
--   threads                             source_thread_id
--   events                              source_event_id
--   issue_external_identity_mappings    source_issue_identity_mapping_id
--   thread_external_series_mappings     source_thread_series_mapping_id
--   issue_metadata_corrections          source_issue_metadata_correction_id
--   issue_read_operation_items          source_issue_read_operation_item_id
--
-- The arc columns are the live link: one nullable real FOREIGN KEY per parent
-- (DATABASE_DEFAULTS_ADR R2) with ON DELETE SET NULL, so deleting a referenced
-- subject keeps the audit row and drops only the live-link column. The
-- archived source_table/source_id identity is never rewritten or erased: it is
-- the V24 journal record and survives every deletion. The existing
-- user_id/thread_id/issue_id denormalized links keep their own ON DELETE SET
-- NULL foreign keys from U1798307134; this migration adds the source arc
-- beside them.
--
-- Why the arc CHECK is "at most one" and not "= 1": ON DELETE SET NULL must
-- nullify the live-link column when its subject is deleted, and the audit row
-- must survive (V24). PostgreSQL validates CHECK constraints on the UPDATE an
-- FK action performs, so a CHECK (num_nonnulls(...) = 1) would make every
-- subject delete fail with a check violation -- exactly the
-- "undeletable-blocking" outcome this issue forbids. "At most one" preserves
-- the mutual exclusivity the arc requires; "exactly one" stays the writer's
-- contract (the SECURITY DEFINER archive trigger always writes the matching
-- link, and the backfill below links every mappable existing row).
--
-- Two layered CHECK constraints encode the arc.
-- ck_reader_history_records_source_arc_exclusive is the DATABASE_DEFAULTS_ADR
-- R2 num_nonnulls exclusivity, adapted to <= 1 as explained above.
-- ck_reader_history_records_source_arc_agrees pins each link to the table its
-- source_table names, so a row can never claim a parent whose source_table it
-- does not name ("the actual source semantics"). Each arc column maps to
-- exactly one source_table value, so the agrees check also enforces the
-- at-most-one cardinality; the exclusive check keeps that ADR rule explicit
-- and independent of the agrees check.
--
-- The legacy: #7598 marker on reader_history_records.source_id is intentionally
-- RETAINED, not removed. source_id remains an unconstrained archive-identity
-- column (a polymorphic reference cannot carry a single foreign key), so the
-- #7592 schema guard (R2) still requires an FK, an external-id comment, or a
-- legacy: #<open issue> comment; #7598 is open and owns this debt until the
-- separate drop migration retires source_table/source_id (the tag_assignments
-- precedent: U1798040113 added the arc, U1798347186 dropped the legacy table,
-- and its marker died with the column). Removing the marker here would fail
-- the guard, and the ADR forbids broadening the exemption classes.
--
-- Additive only (R10): this migration adds columns, constraints and indexes,
-- links existing rows, and updates the two trigger functions. It drops
-- nothing and rewrites no archived identity.

LOCK TABLE public.reader_history_records IN SHARE ROW EXCLUSIVE MODE;

ALTER TABLE public.reader_history_records
    ADD COLUMN source_issue_id integer
        REFERENCES public.issues (id) ON DELETE SET NULL,
    ADD COLUMN source_thread_id integer
        REFERENCES public.threads (id) ON DELETE SET NULL,
    ADD COLUMN source_event_id integer
        REFERENCES public.events (id) ON DELETE SET NULL,
    ADD COLUMN source_issue_identity_mapping_id integer
        REFERENCES public.issue_external_identity_mappings (id) ON DELETE SET NULL,
    ADD COLUMN source_thread_series_mapping_id integer
        REFERENCES public.thread_external_series_mappings (id) ON DELETE SET NULL,
    ADD COLUMN source_issue_metadata_correction_id integer
        REFERENCES public.issue_metadata_corrections (id) ON DELETE SET NULL,
    ADD COLUMN source_issue_read_operation_item_id bigint
        REFERENCES public.issue_read_operation_items (id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_records
    ADD CONSTRAINT ck_reader_history_records_source_arc_exclusive CHECK (
        num_nonnulls(
            source_issue_id,
            source_thread_id,
            source_event_id,
            source_issue_identity_mapping_id,
            source_thread_series_mapping_id,
            source_issue_metadata_correction_id,
            source_issue_read_operation_item_id
        ) <= 1
    ),
    ADD CONSTRAINT ck_reader_history_records_source_arc_agrees CHECK (
        (source_issue_id IS NULL OR source_table = 'issues')
        AND (source_thread_id IS NULL OR source_table = 'threads')
        AND (source_event_id IS NULL OR source_table = 'events')
        AND (source_issue_identity_mapping_id IS NULL
             OR source_table = 'issue_external_identity_mappings')
        AND (source_thread_series_mapping_id IS NULL
             OR source_table = 'thread_external_series_mappings')
        AND (source_issue_metadata_correction_id IS NULL
             OR source_table = 'issue_metadata_corrections')
        AND (source_issue_read_operation_item_id IS NULL
             OR source_table = 'issue_read_operation_items')
    );

-- R3: every foreign key is indexed on its leading column. Partial indexes keep
-- the archive small; the predicate is implied by the nullable FK columns.
CREATE INDEX ix_reader_history_records_source_issue_id
    ON public.reader_history_records (source_issue_id)
    WHERE source_issue_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_thread_id
    ON public.reader_history_records (source_thread_id)
    WHERE source_thread_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_event_id
    ON public.reader_history_records (source_event_id)
    WHERE source_event_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_issue_identity_mapping_id
    ON public.reader_history_records (source_issue_identity_mapping_id)
    WHERE source_issue_identity_mapping_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_thread_series_mapping_id
    ON public.reader_history_records (source_thread_series_mapping_id)
    WHERE source_thread_series_mapping_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_issue_metadata_correction_id
    ON public.reader_history_records (source_issue_metadata_correction_id)
    WHERE source_issue_metadata_correction_id IS NOT NULL;
CREATE INDEX ix_reader_history_records_source_issue_read_operation_item_id
    ON public.reader_history_records (source_issue_read_operation_item_id)
    WHERE source_issue_read_operation_item_id IS NOT NULL;

-- Link every existing row whose archived source still exists to its arc
-- column. Orphan links (the source row is already gone) and unmappable source
-- tables keep a NULL arc link; the archived source_table/source_id identity is
-- kept either way, so no history is erased or reinterpreted. Counts are
-- reported, never silent. The update runs inside maintenance mode because the
-- append-only trigger blocks ordinary UPDATEs.
DO $$
DECLARE
    v_linked_issues bigint;
    v_linked_threads bigint;
    v_linked_events bigint;
    v_linked_issue_identity_mappings bigint;
    v_linked_thread_series_mappings bigint;
    v_linked_issue_metadata_corrections bigint;
    v_linked_issue_read_operation_items bigint;
    v_linked bigint;
    v_total bigint;
    v_orphan bigint;
    v_unmappable bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);

    UPDATE public.reader_history_records r
    SET source_issue_id = r.source_id::integer
    WHERE r.source_table = 'issues'
      AND EXISTS (SELECT 1 FROM public.issues i WHERE i.id = r.source_id);
    GET DIAGNOSTICS v_linked_issues = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_thread_id = r.source_id::integer
    WHERE r.source_table = 'threads'
      AND EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.source_id);
    GET DIAGNOSTICS v_linked_threads = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_event_id = r.source_id::integer
    WHERE r.source_table = 'events'
      AND EXISTS (SELECT 1 FROM public.events e WHERE e.id = r.source_id);
    GET DIAGNOSTICS v_linked_events = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_issue_identity_mapping_id = r.source_id::integer
    WHERE r.source_table = 'issue_external_identity_mappings'
      AND EXISTS (SELECT 1 FROM public.issue_external_identity_mappings m
                  WHERE m.id = r.source_id);
    GET DIAGNOSTICS v_linked_issue_identity_mappings = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_thread_series_mapping_id = r.source_id::integer
    WHERE r.source_table = 'thread_external_series_mappings'
      AND EXISTS (SELECT 1 FROM public.thread_external_series_mappings m
                  WHERE m.id = r.source_id);
    GET DIAGNOSTICS v_linked_thread_series_mappings = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_issue_metadata_correction_id = r.source_id::integer
    WHERE r.source_table = 'issue_metadata_corrections'
      AND EXISTS (SELECT 1 FROM public.issue_metadata_corrections c
                  WHERE c.id = r.source_id);
    GET DIAGNOSTICS v_linked_issue_metadata_corrections = ROW_COUNT;

    UPDATE public.reader_history_records r
    SET source_issue_read_operation_item_id = r.source_id
    WHERE r.source_table = 'issue_read_operation_items'
      AND EXISTS (SELECT 1 FROM public.issue_read_operation_items i
                  WHERE i.id = r.source_id);
    GET DIAGNOSTICS v_linked_issue_read_operation_items = ROW_COUNT;

    v_linked := v_linked_issues + v_linked_threads + v_linked_events
        + v_linked_issue_identity_mappings + v_linked_thread_series_mappings
        + v_linked_issue_metadata_corrections + v_linked_issue_read_operation_items;

    SELECT count(*) INTO v_total FROM public.reader_history_records;

    -- A mapped row whose arc column is still NULL is an orphan: its archived
    -- source row no longer exists.
    SELECT count(*) INTO v_orphan FROM public.reader_history_records r
    WHERE (r.source_table = 'issues' AND r.source_issue_id IS NULL)
       OR (r.source_table = 'threads' AND r.source_thread_id IS NULL)
       OR (r.source_table = 'events' AND r.source_event_id IS NULL)
       OR (r.source_table = 'issue_external_identity_mappings'
           AND r.source_issue_identity_mapping_id IS NULL)
       OR (r.source_table = 'thread_external_series_mappings'
           AND r.source_thread_series_mapping_id IS NULL)
       OR (r.source_table = 'issue_metadata_corrections'
           AND r.source_issue_metadata_correction_id IS NULL)
       OR (r.source_table = 'issue_read_operation_items'
           AND r.source_issue_read_operation_item_id IS NULL);

    SELECT count(*) INTO v_unmappable FROM public.reader_history_records
    WHERE source_table NOT IN (
        'issues', 'threads', 'events',
        'issue_external_identity_mappings', 'thread_external_series_mappings',
        'issue_metadata_corrections', 'issue_read_operation_items');

    RAISE NOTICE 'reader_history_records source arc: % rows, % linked, % orphan, % unmappable',
        v_total, v_linked, v_orphan, v_unmappable;

    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
END
$$;

-- The immutable trigger must permit the FK-driven nullification of the new arc
-- columns, exactly as it already does for user_id/thread_id/issue_id: an ON
-- DELETE SET NULL action performs an UPDATE that moves one link column from a
-- value to NULL while every other column is unchanged.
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
    -- SET NULL foreign keys on user_id/thread_id/issue_id and on the
    -- source-exclusive-arc columns perform exactly such updates when a
    -- referenced subject is deleted, and the trigger cannot tell an FK-driven
    -- nullification apart from ordinary DML. Direct link-column nulling is
    -- therefore not separately rejected by the trigger; in production it is
    -- blocked because INSERT/UPDATE/DELETE on this journal are revoked from
    -- PUBLIC (the SECURITY DEFINER archive triggers and purge_account are the
    -- only writers). The maintenance setting still permits intentional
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
       AND NEW.recorded_at = OLD.recorded_at
       AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id
            OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id
            OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id
            OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.source_issue_id IS NOT DISTINCT FROM OLD.source_issue_id
            OR (OLD.source_issue_id IS NOT NULL AND NEW.source_issue_id IS NULL))
       AND (NEW.source_thread_id IS NOT DISTINCT FROM OLD.source_thread_id
            OR (OLD.source_thread_id IS NOT NULL AND NEW.source_thread_id IS NULL))
       AND (NEW.source_event_id IS NOT DISTINCT FROM OLD.source_event_id
            OR (OLD.source_event_id IS NOT NULL AND NEW.source_event_id IS NULL))
       AND (NEW.source_issue_identity_mapping_id IS NOT DISTINCT FROM OLD.source_issue_identity_mapping_id
            OR (OLD.source_issue_identity_mapping_id IS NOT NULL
                AND NEW.source_issue_identity_mapping_id IS NULL))
       AND (NEW.source_thread_series_mapping_id IS NOT DISTINCT FROM OLD.source_thread_series_mapping_id
            OR (OLD.source_thread_series_mapping_id IS NOT NULL
                AND NEW.source_thread_series_mapping_id IS NULL))
       AND (NEW.source_issue_metadata_correction_id IS NOT DISTINCT FROM OLD.source_issue_metadata_correction_id
            OR (OLD.source_issue_metadata_correction_id IS NOT NULL
                AND NEW.source_issue_metadata_correction_id IS NULL))
       AND (NEW.source_issue_read_operation_item_id IS NOT DISTINCT FROM OLD.source_issue_read_operation_item_id
            OR (OLD.source_issue_read_operation_item_id IS NOT NULL
                AND NEW.source_issue_read_operation_item_id IS NULL))
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

-- The archive trigger dual-writes the exclusive-arc live link beside the
-- archived source_table/source_id identity. Only the column matching
-- TG_TABLE_NAME is considered, and only while its target row still exists (the
-- same rule the denormalized links above already follow); the archived identity
-- is preserved regardless.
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
    v_source_id bigint;
    v_arc_issue_id integer;
    v_arc_thread_id integer;
    v_arc_event_id integer;
    v_arc_issue_identity_mapping_id integer;
    v_arc_thread_series_mapping_id integer;
    v_arc_issue_metadata_correction_id integer;
    v_arc_issue_read_operation_item_id bigint;
BEGIN
    -- A sanctioned account purge removes the account's rows without a copy.
    IF public.account_purge_active() THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    IF TG_OP = 'UPDATE' THEN
        new_data := to_jsonb(NEW);
    END IF;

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

    -- The denormalized FK links are ON DELETE SET NULL and the targets may be
    -- mid-cascade / already gone. Keep a link only when its target exists;
    -- source_id preserves the identity regardless.
    IF v_user_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = v_user_id) THEN
        v_user_id := NULL;
    END IF;
    IF v_thread_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = v_thread_id) THEN
        v_thread_id := NULL;
    END IF;
    IF v_issue_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = v_issue_id) THEN
        v_issue_id := NULL;
    END IF;

    -- The exclusive-arc live link. Exactly the column matching TG_TABLE_NAME is
    -- considered, and only while its target row still exists; the archived
    -- source_table/source_id identity is written regardless.
    v_source_id := (old_data ->> 'id')::bigint;
    v_arc_issue_id := NULL;
    v_arc_thread_id := NULL;
    v_arc_event_id := NULL;
    v_arc_issue_identity_mapping_id := NULL;
    v_arc_thread_series_mapping_id := NULL;
    v_arc_issue_metadata_correction_id := NULL;
    v_arc_issue_read_operation_item_id := NULL;

    IF TG_TABLE_NAME = 'issues'
       AND EXISTS (SELECT 1 FROM public.issues i WHERE i.id = v_source_id) THEN
        v_arc_issue_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'threads'
       AND EXISTS (SELECT 1 FROM public.threads t WHERE t.id = v_source_id) THEN
        v_arc_thread_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'events'
       AND EXISTS (SELECT 1 FROM public.events e WHERE e.id = v_source_id) THEN
        v_arc_event_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'issue_external_identity_mappings'
       AND EXISTS (SELECT 1 FROM public.issue_external_identity_mappings m
                   WHERE m.id = v_source_id) THEN
        v_arc_issue_identity_mapping_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'thread_external_series_mappings'
       AND EXISTS (SELECT 1 FROM public.thread_external_series_mappings m
                   WHERE m.id = v_source_id) THEN
        v_arc_thread_series_mapping_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'issue_metadata_corrections'
       AND EXISTS (SELECT 1 FROM public.issue_metadata_corrections c
                   WHERE c.id = v_source_id) THEN
        v_arc_issue_metadata_correction_id := v_source_id::integer;
    END IF;
    IF TG_TABLE_NAME = 'issue_read_operation_items'
       AND EXISTS (SELECT 1 FROM public.issue_read_operation_items i
                   WHERE i.id = v_source_id) THEN
        v_arc_issue_read_operation_item_id := v_source_id;
    END IF;

    INSERT INTO public.reader_history_records (
        source_table, source_id, operation, reason, user_id, thread_id,
        issue_id, issue_number, event_type, rating, occurred_at,
        source_issue_id, source_thread_id, source_event_id,
        source_issue_identity_mapping_id, source_thread_series_mapping_id,
        source_issue_metadata_correction_id, source_issue_read_operation_item_id
    ) VALUES (
        TG_TABLE_NAME, (old_data ->> 'id')::bigint, v_operation, v_reason,
        v_user_id, v_thread_id, v_issue_id, v_issue_number, v_event_type,
        v_rating, v_occurred_at,
        v_arc_issue_id, v_arc_thread_id, v_arc_event_id,
        v_arc_issue_identity_mapping_id, v_arc_thread_series_mapping_id,
        v_arc_issue_metadata_correction_id, v_arc_issue_read_operation_item_id
    ) RETURNING id INTO v_history_id;

    PERFORM public.reader_history_archive_typed(
        v_history_id, TG_TABLE_NAME, v_reason, now(), old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END;
$$;
