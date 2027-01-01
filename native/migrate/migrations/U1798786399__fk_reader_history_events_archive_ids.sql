-- #8312 (part of #7598): constrain reader_history_events_archive legacy
-- #7598 id columns with history-preserving foreign keys.
--
-- The owner audit for #7598 is explicit: ids of deleted rows are not kept, so
-- there is no immutable-audit exception. Sixteen columns are genuine local
-- references that mirror the live event row; each gets a real foreign key with
-- ON DELETE SET NULL. Deleting the referenced subject keeps the archive row
-- and drops only the dead link. Their legacy: #7598 comments are removed.
--
-- Column semantics (all local live references):
--   id                       -> events(id)              historical event id
--   selected_thread_id       -> threads(id)             thread selected during roll/rate
--   thread_id                -> threads(id)             thread owning the event
--   issue_id                 -> issues(id)              issue involved in event
--   source_roll_event_id     -> events(id)              roll event that generated this event
--   user_id                  -> users(id)               user who performed the action
--   linked_roll_event_id     -> events(id)              linked roll event (for recommendation)
--   rating_dice_event_id     -> events(id)              dice event for rating
--   undone_by_snapshot_id    -> snapshots(id)           undo snapshot that undid this event
--   snoozed_thread_id        -> threads(id)             snoozed thread
--   dice_command_thread_id   -> threads(id)             thread targeted by a dice command
--   dice_command_issue_id    -> issues(id)              issue targeted by a dice command
--   undo_snapshot_id         -> snapshots(id)           undo evidence snapshot
--   repair_prerequisite_id   -> dependencies(id)        reader-authored prerequisite edge
--   repair_list_id           -> custom_cbl_lists(id)    Reading List
--   repair_issue_id          -> issues(id)              Reading List entry issue
--
-- session_id is the one retired local id: its target table `sessions` was
-- dropped by U1797800098__drop_obsolete_sessions_storage.sql (#5886). No live
-- target exists, and ids of deleted rows are not kept, so existing values are
-- nulled and the column is marked 'retired-id' (the guard-recognized retired
-- local id marker documented in DATABASE_DEFAULTS_ADR). Its writer always
-- stores NULL. No legacy: #7598 marker remains on the table.

LOCK TABLE public.reader_history_events_archive IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links (existing archive rows whose target rows are gone) and
-- retired session ids so the new foreign keys can be added without violating
-- them. The archive rows are kept; only dead or retired links are dropped.

DO $$
DECLARE
    v_id bigint;
    v_selected_thread_id bigint;
    v_thread_id bigint;
    v_issue_id bigint;
    v_source_roll_event_id bigint;
    v_user_id bigint;
    v_linked_roll_event_id bigint;
    v_rating_dice_event_id bigint;
    v_undone_by_snapshot_id bigint;
    v_session_id bigint;
    v_snoozed_thread_id bigint;
    v_dice_command_thread_id bigint;
    v_dice_command_issue_id bigint;
    v_undo_snapshot_id bigint;
    v_repair_prerequisite_id bigint;
    v_repair_list_id bigint;
    v_repair_issue_id bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_events_archive r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.events t WHERE t.id = r.id);
    GET DIAGNOSTICS v_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET selected_thread_id = NULL
     WHERE r.selected_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.selected_thread_id);
    GET DIAGNOSTICS v_selected_thread_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET thread_id = NULL
     WHERE r.thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    GET DIAGNOSTICS v_thread_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET issue_id = NULL
     WHERE r.issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.issue_id);
    GET DIAGNOSTICS v_issue_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET source_roll_event_id = NULL
     WHERE r.source_roll_event_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.events t WHERE t.id = r.source_roll_event_id);
    GET DIAGNOSTICS v_source_roll_event_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET user_id = NULL
     WHERE r.user_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.users t WHERE t.id = r.user_id);
    GET DIAGNOSTICS v_user_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET linked_roll_event_id = NULL
     WHERE r.linked_roll_event_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.events t WHERE t.id = r.linked_roll_event_id);
    GET DIAGNOSTICS v_linked_roll_event_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET rating_dice_event_id = NULL
     WHERE r.rating_dice_event_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.events t WHERE t.id = r.rating_dice_event_id);
    GET DIAGNOSTICS v_rating_dice_event_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET undone_by_snapshot_id = NULL
     WHERE r.undone_by_snapshot_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.snapshots t WHERE t.id = r.undone_by_snapshot_id);
    GET DIAGNOSTICS v_undone_by_snapshot_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive
       SET session_id = NULL
     WHERE session_id IS NOT NULL;
    GET DIAGNOSTICS v_session_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET snoozed_thread_id = NULL
     WHERE r.snoozed_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.snoozed_thread_id);
    GET DIAGNOSTICS v_snoozed_thread_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET dice_command_thread_id = NULL
     WHERE r.dice_command_thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.dice_command_thread_id);
    GET DIAGNOSTICS v_dice_command_thread_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET dice_command_issue_id = NULL
     WHERE r.dice_command_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.dice_command_issue_id);
    GET DIAGNOSTICS v_dice_command_issue_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET undo_snapshot_id = NULL
     WHERE r.undo_snapshot_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.snapshots t WHERE t.id = r.undo_snapshot_id);
    GET DIAGNOSTICS v_undo_snapshot_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET repair_prerequisite_id = NULL
     WHERE r.repair_prerequisite_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.dependencies t WHERE t.id = r.repair_prerequisite_id);
    GET DIAGNOSTICS v_repair_prerequisite_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET repair_list_id = NULL
     WHERE r.repair_list_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists t WHERE t.id = r.repair_list_id);
    GET DIAGNOSTICS v_repair_list_id = ROW_COUNT;
    UPDATE public.reader_history_events_archive r
       SET repair_issue_id = NULL
     WHERE r.repair_issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.repair_issue_id);
    GET DIAGNOSTICS v_repair_issue_id = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history_events_archive unlinked: % id, % selected_thread_id, % thread_id, % issue_id, % source_roll_event_id, % user_id, % linked_roll_event_id, % rating_dice_event_id, % undone_by_snapshot_id, % session_id, % snoozed_thread_id, % dice_command_thread_id, % dice_command_issue_id, % undo_snapshot_id, % repair_prerequisite_id, % repair_list_id, % repair_issue_id',
        v_id, v_selected_thread_id, v_thread_id, v_issue_id, v_source_roll_event_id, v_user_id, v_linked_roll_event_id, v_rating_dice_event_id, v_undone_by_snapshot_id, v_session_id, v_snoozed_thread_id, v_dice_command_thread_id, v_dice_command_issue_id, v_undo_snapshot_id, v_repair_prerequisite_id, v_repair_list_id, v_repair_issue_id;
END
$$;

-- Link columns may only move from a value to NULL when every other column is
-- unchanged: ON DELETE SET NULL performs exactly such updates when a live row
-- is deleted, and the trigger cannot distinguish an FK-driven nullification
-- from ordinary DML.

CREATE OR REPLACE FUNCTION public.reader_history_events_archive_immutable()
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
    IF TG_OP = 'UPDATE'
       AND NEW.history_record_id IS NOT DISTINCT FROM OLD.history_record_id
       AND NEW.reason IS NOT DISTINCT FROM OLD.reason
       AND NEW.archived_at IS NOT DISTINCT FROM OLD.archived_at
       AND NEW.type IS NOT DISTINCT FROM OLD.type
       AND NEW."timestamp" IS NOT DISTINCT FROM OLD."timestamp"
       AND NEW.die IS NOT DISTINCT FROM OLD.die
       AND NEW.result IS NOT DISTINCT FROM OLD.result
       AND NEW.selection_method IS NOT DISTINCT FROM OLD.selection_method
       AND NEW.rating IS NOT DISTINCT FROM OLD.rating
       AND NEW.issues_read IS NOT DISTINCT FROM OLD.issues_read
       AND NEW.queue_move IS NOT DISTINCT FROM OLD.queue_move
       AND NEW.die_after IS NOT DISTINCT FROM OLD.die_after
       AND NEW.issue_number IS NOT DISTINCT FROM OLD.issue_number
       AND NEW.recommendation_reason_codes IS NOT DISTINCT FROM OLD.recommendation_reason_codes
       AND NEW.recommendation_context::text IS NOT DISTINCT FROM OLD.recommendation_context::text
       AND NEW.context::text IS NOT DISTINCT FROM OLD.context::text
       AND NEW.dice_command_key IS NOT DISTINCT FROM OLD.dice_command_key
       AND NEW.issue_command_key IS NOT DISTINCT FROM OLD.issue_command_key
       AND NEW.roll_offer_key IS NOT DISTINCT FROM OLD.roll_offer_key
       AND NEW.idempotency_key IS NOT DISTINCT FROM OLD.idempotency_key
       AND NEW.event_source IS NOT DISTINCT FROM OLD.event_source
       AND NEW.undo_of_issue_read_operation IS NOT DISTINCT FROM OLD.undo_of_issue_read_operation
       AND NEW.shuffled_count IS NOT DISTINCT FROM OLD.shuffled_count
       AND NEW.face_landings IS NOT DISTINCT FROM OLD.face_landings
       AND NEW.resolving_face IS NOT DISTINCT FROM OLD.resolving_face
       AND NEW.direct_face IS NOT DISTINCT FROM OLD.direct_face
       AND NEW.reading_bandwidth IS NOT DISTINCT FROM OLD.reading_bandwidth
       AND NEW.reading_intent IS NOT DISTINCT FROM OLD.reading_intent
       AND NEW.reading_suggested IS NOT DISTINCT FROM OLD.reading_suggested
       AND NEW.dice_command_kind IS NOT DISTINCT FROM OLD.dice_command_kind
       AND NEW.dice_command_die IS NOT DISTINCT FROM OLD.dice_command_die
       AND NEW.dice_command_rating IS NOT DISTINCT FROM OLD.dice_command_rating
       AND NEW.automatic_die_after IS NOT DISTINCT FROM OLD.automatic_die_after
       AND NEW.repair_action IS NOT DISTINCT FROM OLD.repair_action
       AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
       AND (NEW.selected_thread_id IS NOT DISTINCT FROM OLD.selected_thread_id OR (OLD.selected_thread_id IS NOT NULL AND NEW.selected_thread_id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.source_roll_event_id IS NOT DISTINCT FROM OLD.source_roll_event_id OR (OLD.source_roll_event_id IS NOT NULL AND NEW.source_roll_event_id IS NULL))
       AND (NEW.user_id IS NOT DISTINCT FROM OLD.user_id OR (OLD.user_id IS NOT NULL AND NEW.user_id IS NULL))
       AND (NEW.linked_roll_event_id IS NOT DISTINCT FROM OLD.linked_roll_event_id OR (OLD.linked_roll_event_id IS NOT NULL AND NEW.linked_roll_event_id IS NULL))
       AND (NEW.rating_dice_event_id IS NOT DISTINCT FROM OLD.rating_dice_event_id OR (OLD.rating_dice_event_id IS NOT NULL AND NEW.rating_dice_event_id IS NULL))
       AND (NEW.undone_by_snapshot_id IS NOT DISTINCT FROM OLD.undone_by_snapshot_id OR (OLD.undone_by_snapshot_id IS NOT NULL AND NEW.undone_by_snapshot_id IS NULL))
       AND (NEW.session_id IS NOT DISTINCT FROM OLD.session_id OR (OLD.session_id IS NOT NULL AND NEW.session_id IS NULL))
       AND (NEW.snoozed_thread_id IS NOT DISTINCT FROM OLD.snoozed_thread_id OR (OLD.snoozed_thread_id IS NOT NULL AND NEW.snoozed_thread_id IS NULL))
       AND (NEW.dice_command_thread_id IS NOT DISTINCT FROM OLD.dice_command_thread_id OR (OLD.dice_command_thread_id IS NOT NULL AND NEW.dice_command_thread_id IS NULL))
       AND (NEW.dice_command_issue_id IS NOT DISTINCT FROM OLD.dice_command_issue_id OR (OLD.dice_command_issue_id IS NOT NULL AND NEW.dice_command_issue_id IS NULL))
       AND (NEW.undo_snapshot_id IS NOT DISTINCT FROM OLD.undo_snapshot_id OR (OLD.undo_snapshot_id IS NOT NULL AND NEW.undo_snapshot_id IS NULL))
       AND (NEW.repair_prerequisite_id IS NOT DISTINCT FROM OLD.repair_prerequisite_id OR (OLD.repair_prerequisite_id IS NOT NULL AND NEW.repair_prerequisite_id IS NULL))
       AND (NEW.repair_list_id IS NOT DISTINCT FROM OLD.repair_list_id OR (OLD.repair_list_id IS NOT NULL AND NEW.repair_list_id IS NULL))
       AND (NEW.repair_issue_id IS NOT DISTINCT FROM OLD.repair_issue_id OR (OLD.repair_issue_id IS NOT NULL AND NEW.repair_issue_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_events_archive_immutable ON public.reader_history_events_archive;
CREATE TRIGGER tr_reader_history_events_archive_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_events_archive
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_events_archive_immutable();

ALTER TABLE public.reader_history_events_archive
    ADD CONSTRAINT reader_history_events_archive_id_fkey
        FOREIGN KEY (id) REFERENCES public.events(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_selected_thread_id_fkey
        FOREIGN KEY (selected_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_source_roll_event_id_fkey
        FOREIGN KEY (source_roll_event_id) REFERENCES public.events(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_linked_roll_event_id_fkey
        FOREIGN KEY (linked_roll_event_id) REFERENCES public.events(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_rating_dice_event_id_fkey
        FOREIGN KEY (rating_dice_event_id) REFERENCES public.events(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_undone_by_snapshot_id_fkey
        FOREIGN KEY (undone_by_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_snoozed_thread_id_fkey
        FOREIGN KEY (snoozed_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_dice_command_thread_id_fkey
        FOREIGN KEY (dice_command_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_dice_command_issue_id_fkey
        FOREIGN KEY (dice_command_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_undo_snapshot_id_fkey
        FOREIGN KEY (undo_snapshot_id) REFERENCES public.snapshots(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_repair_prerequisite_id_fkey
        FOREIGN KEY (repair_prerequisite_id) REFERENCES public.dependencies(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_repair_list_id_fkey
        FOREIGN KEY (repair_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_events_archive_repair_issue_id_fkey
        FOREIGN KEY (repair_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT ck_reader_history_events_archive_session_retired
        CHECK (session_id IS NULL);

CREATE INDEX ix_reader_history_events_archive_id_fk
    ON public.reader_history_events_archive(id);
CREATE INDEX ix_reader_history_events_archive_selected_thread_id_fk
    ON public.reader_history_events_archive(selected_thread_id);
CREATE INDEX ix_reader_history_events_archive_thread_id_fk
    ON public.reader_history_events_archive(thread_id);
CREATE INDEX ix_reader_history_events_archive_issue_id_fk
    ON public.reader_history_events_archive(issue_id);
CREATE INDEX ix_reader_history_events_archive_source_roll_event_id_fk
    ON public.reader_history_events_archive(source_roll_event_id);
CREATE INDEX ix_reader_history_events_archive_user_id_fk
    ON public.reader_history_events_archive(user_id);
CREATE INDEX ix_reader_history_events_archive_linked_roll_event_id_fk
    ON public.reader_history_events_archive(linked_roll_event_id);
CREATE INDEX ix_reader_history_events_archive_rating_dice_event_id_fk
    ON public.reader_history_events_archive(rating_dice_event_id);
CREATE INDEX ix_reader_history_events_archive_undone_by_snapshot_id_fk
    ON public.reader_history_events_archive(undone_by_snapshot_id);
CREATE INDEX ix_reader_history_events_archive_snoozed_thread_id_fk
    ON public.reader_history_events_archive(snoozed_thread_id);
CREATE INDEX ix_reader_history_events_archive_dice_command_thread_id_fk
    ON public.reader_history_events_archive(dice_command_thread_id);
CREATE INDEX ix_reader_history_events_archive_dice_command_issue_id_fk
    ON public.reader_history_events_archive(dice_command_issue_id);
CREATE INDEX ix_reader_history_events_archive_undo_snapshot_id_fk
    ON public.reader_history_events_archive(undo_snapshot_id);
CREATE INDEX ix_reader_history_events_archive_repair_prerequisite_id_fk
    ON public.reader_history_events_archive(repair_prerequisite_id);
CREATE INDEX ix_reader_history_events_archive_repair_list_id_fk
    ON public.reader_history_events_archive(repair_list_id);
CREATE INDEX ix_reader_history_events_archive_repair_issue_id_fk
    ON public.reader_history_events_archive(repair_issue_id);

COMMENT ON COLUMN public.reader_history_events_archive.id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.selected_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.source_roll_event_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.user_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.linked_roll_event_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.rating_dice_event_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.undone_by_snapshot_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.session_id IS 'retired-id';
COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS NULL;

-- The typed archive writer keeps a link only when its target row exists;
-- dangling values are nulled instead of violating the new foreign keys. It
-- also never stores a retired session id.
CREATE OR REPLACE FUNCTION public.reader_history_archive_typed(
    p_history_id bigint,
    p_source_table text,
    p_reason text,
    p_archived_at timestamp with time zone,
    p_row jsonb
)
RETURNS void
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
BEGIN
    IF NOT public.reader_history_row_valid(p_source_table, p_row) THEN
        RAISE WARNING 'reader history typed archive skipped % row %: shape does not match', p_source_table, p_history_id;
        RETURN;
    END IF;

    IF p_source_table = 'issues' THEN
        INSERT INTO public.reader_history_issues (
            history_record_id, reason, archived_at, id, thread_id,
            issue_number, status, read_at, created_at, "position",
            catalog_issue_id, merged_into_issue_id, merged_at,
            issue_number_alias, global_issue_mapping_id, on_sale_date
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'id')::integer),
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'thread_id')::integer),
            p_row ->> 'issue_number', p_row ->> 'status',
            (p_row ->> 'read_at')::timestamptz,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'position')::integer,
            (SELECT c.id FROM public.catalog_issues c WHERE c.id = (p_row ->> 'catalog_issue_id')::bigint),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'merged_into_issue_id')::integer),
            (p_row ->> 'merged_at')::timestamptz,
            p_row ->> 'issue_number_alias',
            (SELECT m.id FROM public.global_comicvine_issue_mappings m WHERE m.id = (p_row ->> 'global_issue_mapping_id')::integer),
            (p_row ->> 'on_sale_date')::date
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'threads' THEN
        INSERT INTO public.reader_history_threads (
            history_record_id, reason, archived_at, id, user_id, title,
            format, status, queue_position, queue_position_is_manual,
            queue_order_key, is_blocked, issues_remaining,
            publishing_run_complete, notes, is_test, last_rating,
            last_activity_at, catalog_series_id, global_series_mapping_id,
            queue_exclusion_group_id, created_at, total_issues,
            next_unread_issue_id, reading_progress
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'id')::integer),
            (SELECT u.id FROM public.users u WHERE u.id = (p_row ->> 'user_id')::integer),
            p_row ->> 'title', p_row ->> 'format', p_row ->> 'status',
            (p_row ->> 'queue_position')::integer,
            (p_row ->> 'queue_position_is_manual')::boolean,
            (p_row ->> 'queue_order_key')::bigint,
            (p_row ->> 'is_blocked')::boolean,
            (p_row ->> 'issues_remaining')::integer,
            (p_row ->> 'publishing_run_complete')::boolean,
            p_row ->> 'notes', (p_row ->> 'is_test')::boolean,
            (p_row ->> 'last_rating')::double precision,
            (p_row ->> 'last_activity_at')::timestamptz,
            (SELECT c.id FROM public.catalog_series c WHERE c.id = (p_row ->> 'catalog_series_id')::bigint),
            (SELECT m.id FROM public.global_comicvine_series_mappings m WHERE m.id = (p_row ->> 'global_series_mapping_id')::integer),
            (SELECT g.id FROM public.queue_exclusion_groups g WHERE g.id = (p_row ->> 'queue_exclusion_group_id')::integer),
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'total_issues')::integer,
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'next_unread_issue_id')::integer),
            p_row ->> 'reading_progress'
        ) ON CONFLICT (history_record_id) DO NOTHING;
        INSERT INTO public.reader_history_blocked_thread_ids (
            history_record_id, "position", blocked_thread_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer,
               (SELECT t.id FROM public.threads t WHERE t.id = (e.value #>> '{}')::integer)
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(p_row -> 'blocked_by_thread_ids') = 'array'
                 THEN p_row -> 'blocked_by_thread_ids' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS e(value, ordinality)
        ON CONFLICT (history_record_id, "position") DO NOTHING;
        INSERT INTO public.reader_history_blocked_issue_ids (
            history_record_id, "position", blocked_issue_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer,
               (SELECT i.id FROM public.issues i WHERE i.id = (e.value #>> '{}')::integer)
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(p_row -> 'blocked_by_issue_ids') = 'array'
                 THEN p_row -> 'blocked_by_issue_ids' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS e(value, ordinality)
        ON CONFLICT (history_record_id, "position") DO NOTHING;
        INSERT INTO public.reader_history_manual_credits (
            history_record_id, "position", name, role, person_comicvine_id
        )
        SELECT p_history_id, parsed."position", parsed.name, parsed.role, NULL
        FROM public.reader_history_manual_credits_parse(
            COALESCE(p_row -> 'manual_creator_credits', '[]'::jsonb)::json
        ) AS parsed
        ON CONFLICT (history_record_id, "position") DO NOTHING;
    ELSIF p_source_table = 'events' THEN
        INSERT INTO public.reader_history_events_archive (
            history_record_id, reason, archived_at, id, type, "timestamp",
            die, result, selected_thread_id, selection_method, rating,
            issues_read, queue_move, die_after, thread_id, issue_id,
            issue_number, recommendation_reason_codes, source_roll_event_id,
            recommendation_context, context,
            user_id, linked_roll_event_id, rating_dice_event_id,
            dice_command_key, issue_command_key, roll_offer_key,
            idempotency_key, event_source, undone_by_snapshot_id,
            undo_of_issue_read_operation, session_id,
            shuffled_count, snoozed_thread_id, face_landings,
            resolving_face, direct_face, reading_bandwidth, reading_intent,
            reading_suggested, dice_command_kind, dice_command_die,
            dice_command_thread_id, dice_command_issue_id, dice_command_rating,
            undo_snapshot_id, automatic_die_after, repair_action,
            repair_prerequisite_id, repair_list_id, repair_issue_id
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT e.id FROM public.events e WHERE e.id = (p_row ->> 'id')::integer),
            p_row ->> 'type',
            (p_row ->> 'timestamp')::timestamptz,
            (p_row ->> 'die')::integer, (p_row ->> 'result')::integer,
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'selected_thread_id')::integer),
            p_row ->> 'selection_method',
            (p_row ->> 'rating')::double precision,
            (p_row ->> 'issues_read')::integer, p_row ->> 'queue_move',
            (p_row ->> 'die_after')::integer,
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'thread_id')::integer),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'issue_id')::integer),
            p_row ->> 'issue_number',
            CASE WHEN jsonb_typeof(p_row -> 'recommendation_reason_codes') = 'array'
                 THEN ARRAY(SELECT jsonb_array_elements_text(p_row -> 'recommendation_reason_codes'))
                 ELSE NULL END,
            (SELECT e.id FROM public.events e WHERE e.id = (p_row ->> 'source_roll_event_id')::integer),
            (p_row -> 'recommendation_context')::json,
            (p_row -> 'context')::json,
            (SELECT u.id FROM public.users u WHERE u.id = (p_row ->> 'user_id')::integer),
            (SELECT e.id FROM public.events e WHERE e.id = (p_row ->> 'linked_roll_event_id')::integer),
            (SELECT e.id FROM public.events e WHERE e.id = (p_row ->> 'rating_dice_event_id')::integer),
            p_row ->> 'dice_command_key', p_row ->> 'issue_command_key',
            p_row ->> 'roll_offer_key', p_row ->> 'idempotency_key',
            p_row ->> 'event_source',
            (SELECT s.id FROM public.snapshots s WHERE s.id = (p_row ->> 'undone_by_snapshot_id')::integer),
            (p_row ->> 'undo_of_issue_read_operation')::bigint,
            NULL,
            (p_row ->> 'shuffled_count')::integer,
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'snoozed_thread_id')::integer),
            CASE WHEN jsonb_typeof(p_row -> 'face_landings') = 'array'
                 THEN ARRAY(SELECT (value #>> '{}')::integer FROM jsonb_array_elements(p_row -> 'face_landings') AS value)
                 ELSE NULL END,
            (p_row ->> 'resolving_face')::integer,
            (p_row ->> 'direct_face')::integer,
            p_row ->> 'reading_bandwidth',
            p_row ->> 'reading_intent',
            (p_row ->> 'reading_suggested')::boolean,
            p_row ->> 'dice_command_kind',
            (p_row ->> 'dice_command_die')::integer,
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'dice_command_thread_id')::integer),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'dice_command_issue_id')::integer),
            (p_row ->> 'dice_command_rating')::double precision,
            (SELECT s.id FROM public.snapshots s WHERE s.id = (p_row ->> 'undo_snapshot_id')::integer),
            (p_row ->> 'automatic_die_after')::integer,
            p_row ->> 'repair_action',
            (SELECT d.id FROM public.dependencies d WHERE d.id = (p_row ->> 'repair_prerequisite_id')::integer),
            (SELECT l.id FROM public.custom_cbl_lists l WHERE l.id = (p_row ->> 'repair_list_id')::integer),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'repair_issue_id')::integer)
        ) ON CONFLICT (history_record_id) DO NOTHING;

        -- Dual-write recommendation_context typed storage from payload.
        INSERT INTO public.reader_history_event_recommendation_contexts (
            history_record_id, context_version,
            sc_thread_id, sc_issue_id, sc_has_issue_number, sc_issue_number,
            sc_has_effort_minutes, sc_effort_minutes, sc_has_effort_band, sc_effort_band,
            sc_has_effort_source, sc_effort_source, sc_has_effort_confidence, sc_effort_confidence,
            sc_has_effort_sample_count, sc_effort_sample_count,
            has_candidate_weights, candidate_weights_is_null,
            has_selected_weight, selected_weight,
            has_bandwidth, bandwidth,
            has_bandwidth_source, bandwidth_source,
            has_bandwidth_confidence, bandwidth_confidence,
            has_random_bypass, random_bypass,
            has_balanced_neutrality, balanced_neutrality,
            has_algorithm_version, algorithm_version,
            has_control_mode, control_mode
        )
        SELECT
            p_history_id,
            ((p_row -> 'recommendation_context') ->> 'context_version')::integer,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'thread_id')::integer,
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'issue_id') = 'number' THEN (((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'issue_id')::integer ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'issue_number'),
            CASE WHEN ((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'issue_number' THEN ((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'issue_number' ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'effort_minutes'),
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'effort_minutes') = 'number' THEN (((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'effort_minutes')::double precision ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'effort_band'),
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'effort_band') = 'string' THEN ((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'effort_band' ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'effort_source'),
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'effort_source') = 'string' THEN ((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'effort_source' ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'effort_confidence'),
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'effort_confidence') = 'number' THEN (((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'effort_confidence')::double precision ELSE NULL END,
            (((p_row -> 'recommendation_context') -> 'selected_candidate') ? 'effort_sample_count'),
            CASE WHEN jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'effort_sample_count') = 'number' THEN (((p_row -> 'recommendation_context') -> 'selected_candidate') ->> 'effort_sample_count')::integer ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'candidate_weights'),
            (NOT ((p_row -> 'recommendation_context') ? 'candidate_weights') OR jsonb_typeof((p_row -> 'recommendation_context') -> 'candidate_weights') = 'null'),
            ((p_row -> 'recommendation_context') ? 'selected_weight'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'selected_weight') = 'number' THEN ((p_row -> 'recommendation_context') ->> 'selected_weight')::double precision ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'bandwidth'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'bandwidth') = 'string' THEN (p_row -> 'recommendation_context') ->> 'bandwidth' ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'bandwidth_source'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'bandwidth_source') = 'string' THEN (p_row -> 'recommendation_context') ->> 'bandwidth_source' ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'bandwidth_confidence'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'bandwidth_confidence') = 'number' THEN ((p_row -> 'recommendation_context') ->> 'bandwidth_confidence')::double precision ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'random_bypass'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'random_bypass') = 'boolean' THEN ((p_row -> 'recommendation_context') ->> 'random_bypass')::boolean ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'balanced_neutrality'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'balanced_neutrality') = 'boolean' THEN ((p_row -> 'recommendation_context') ->> 'balanced_neutrality')::boolean ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'algorithm_version'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'algorithm_version') = 'string' THEN (p_row -> 'recommendation_context') ->> 'algorithm_version' ELSE NULL END,
            ((p_row -> 'recommendation_context') ? 'control_mode'),
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'control_mode') = 'string' THEN (p_row -> 'recommendation_context') ->> 'control_mode' ELSE NULL END
        WHERE p_row ? 'recommendation_context'
          AND jsonb_typeof(p_row -> 'recommendation_context') = 'object'
          AND (p_row -> 'recommendation_context') ? 'context_version'
          AND jsonb_typeof((p_row -> 'recommendation_context') -> 'context_version') = 'number'
          AND (p_row -> 'recommendation_context') ? 'selected_candidate'
          AND jsonb_typeof((p_row -> 'recommendation_context') -> 'selected_candidate') = 'object'
          AND jsonb_typeof(((p_row -> 'recommendation_context') -> 'selected_candidate') -> 'thread_id') = 'number'
        ON CONFLICT (history_record_id) DO NOTHING;

        INSERT INTO public.reader_history_event_recommendation_context_candidate_weights (
            history_record_id, position, candidate_id, weight, reasons, factors
        )
        SELECT
            p_history_id,
            (cw.ordinality - 1)::integer,
            ((cw.value ->> 'candidate_id')::double precision)::integer,
            ((cw.value ->> 'weight')::double precision),
            ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'reasons')),
            ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'factors'))
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'candidate_weights') = 'array'
                 THEN (p_row -> 'recommendation_context') -> 'candidate_weights' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS cw(value, ordinality)
        WHERE EXISTS (SELECT 1 FROM public.reader_history_event_recommendation_contexts c WHERE c.history_record_id = p_history_id)
          AND p_row ? 'recommendation_context'
          AND jsonb_typeof((p_row -> 'recommendation_context') -> 'candidate_weights') = 'array'
        ON CONFLICT (history_record_id, position) DO NOTHING;

        -- Fallback: copy from live typed rows when payload lacks JSON context.
        INSERT INTO public.reader_history_event_recommendation_contexts (
            history_record_id, context_version,
            sc_thread_id, sc_issue_id, sc_has_issue_number, sc_issue_number,
            sc_has_effort_minutes, sc_effort_minutes, sc_has_effort_band, sc_effort_band,
            sc_has_effort_source, sc_effort_source, sc_has_effort_confidence, sc_effort_confidence,
            sc_has_effort_sample_count, sc_effort_sample_count,
            has_candidate_weights, candidate_weights_is_null,
            has_selected_weight, selected_weight,
            has_bandwidth, bandwidth,
            has_bandwidth_source, bandwidth_source,
            has_bandwidth_confidence, bandwidth_confidence,
            has_random_bypass, random_bypass,
            has_balanced_neutrality, balanced_neutrality,
            has_algorithm_version, algorithm_version,
            has_control_mode, control_mode
        )
        SELECT
            p_history_id,
            c.context_version,
            c.sc_thread_id, c.sc_issue_id, c.sc_has_issue_number, c.sc_issue_number,
            c.sc_has_effort_minutes, c.sc_effort_minutes, c.sc_has_effort_band, c.sc_effort_band,
            c.sc_has_effort_source, c.sc_effort_source, c.sc_has_effort_confidence, c.sc_effort_confidence,
            c.sc_has_effort_sample_count, c.sc_effort_sample_count,
            c.has_candidate_weights, c.candidate_weights_is_null,
            c.has_selected_weight, c.selected_weight,
            c.has_bandwidth, c.bandwidth,
            c.has_bandwidth_source, c.bandwidth_source,
            c.has_bandwidth_confidence, c.bandwidth_confidence,
            c.has_random_bypass, c.random_bypass,
            c.has_balanced_neutrality, c.balanced_neutrality,
            c.has_algorithm_version, c.algorithm_version,
            c.has_control_mode, c.control_mode
        FROM public.event_recommendation_contexts c
        WHERE c.event_id = (p_row ->> 'id')::integer
          AND NOT EXISTS (SELECT 1 FROM public.reader_history_event_recommendation_contexts x WHERE x.history_record_id = p_history_id)
        ON CONFLICT (history_record_id) DO NOTHING;

        INSERT INTO public.reader_history_event_recommendation_context_candidate_weights (
            history_record_id, position, candidate_id, weight, reasons, factors
        )
        SELECT p_history_id, cw.position, cw.candidate_id, cw.weight, cw.reasons, cw.factors
        FROM public.event_recommendation_context_candidate_weights cw
        WHERE cw.event_id = (p_row ->> 'id')::integer
          AND EXISTS (SELECT 1 FROM public.reader_history_event_recommendation_contexts c WHERE c.history_record_id = p_history_id)
        ON CONFLICT (history_record_id, position) DO NOTHING;

        INSERT INTO public.reader_history_event_rolling_recommendation_contexts (
            history_record_id, schema_version, algorithm_version, control_mode,
            die_size, selected_queue_position, selected_index, selection_method,
            session_timezone, local_hour, selected_thread_last_rating,
            selected_thread_last_activity_at, effort_estimate
        )
        SELECT
            p_history_id,
            ((p_row -> 'rolling_recommendation_context') ->> 'schema_version')::integer,
            (p_row -> 'rolling_recommendation_context') ->> 'algorithm_version',
            COALESCE(
                NULLIF((p_row -> 'rolling_recommendation_context') ->> 'control_mode', ''),
                CASE WHEN (p_row -> 'rolling_recommendation_context') ->> 'algorithm_version' = 'legacy'
                     THEN 'legacy' ELSE 'contextual' END
            ),
            ((p_row -> 'rolling_recommendation_context') ->> 'die_size')::integer,
            ((p_row -> 'rolling_recommendation_context') ->> 'selected_queue_position')::integer,
            ((p_row -> 'rolling_recommendation_context') ->> 'selected_index')::integer,
            (p_row -> 'rolling_recommendation_context') ->> 'selection_method',
            NULLIF((p_row -> 'rolling_recommendation_context') ->> 'session_timezone', ''),
            CASE
                WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'local_hour') = 'number'
                    THEN ((p_row -> 'rolling_recommendation_context') ->> 'local_hour')::integer
                ELSE NULL
            END,
            CASE
                WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'selected_thread_last_rating') = 'number'
                    THEN ((p_row -> 'rolling_recommendation_context') ->> 'selected_thread_last_rating')::double precision
                ELSE NULL
            END,
            CASE
                WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'selected_thread_last_activity_at') = 'string'
                     AND ((p_row -> 'rolling_recommendation_context') ->> 'selected_thread_last_activity_at') <> ''
                    THEN ((p_row -> 'rolling_recommendation_context') ->> 'selected_thread_last_activity_at')::timestamptz
                ELSE NULL
            END,
            CASE
                WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'effort_estimate') = 'string'
                    THEN (p_row -> 'rolling_recommendation_context') ->> 'effort_estimate'
                ELSE NULL
            END
        WHERE p_row ? 'rolling_recommendation_context'
          AND jsonb_typeof(p_row -> 'rolling_recommendation_context') = 'object'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'schema_version') = 'number'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'algorithm_version') = 'string'
          AND (NOT ((p_row -> 'rolling_recommendation_context') ? 'control_mode')
               OR jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'control_mode')
                  IN ('string', 'null'))
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'die_size') = 'number'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'selected_queue_position') = 'number'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'selected_index') = 'number'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'selection_method') = 'string'
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'bounded_candidate_ids') IN ('array', 'null')
          AND NOT EXISTS (
              SELECT 1
              FROM jsonb_array_elements(
                  CASE
                      WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'bounded_candidate_ids') = 'array'
                          THEN (p_row -> 'rolling_recommendation_context') -> 'bounded_candidate_ids'
                      ELSE '[]'::jsonb
                  END
              ) AS elem(value)
              WHERE jsonb_typeof(elem.value) <> 'number'
          )
        ON CONFLICT (history_record_id) DO NOTHING;

        INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates (
            history_record_id, position, candidate_thread_id
        )
        SELECT
            p_history_id,
            (cand.ordinality - 1)::integer,
            (cand.value #>> '{}')::integer
        FROM jsonb_array_elements(
            CASE
                WHEN jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'bounded_candidate_ids') = 'array'
                    THEN (p_row -> 'rolling_recommendation_context') -> 'bounded_candidate_ids'
                ELSE '[]'::jsonb
            END
        ) WITH ORDINALITY AS cand(value, ordinality)
        WHERE EXISTS (
              SELECT 1
              FROM public.reader_history_event_rolling_recommendation_contexts c
              WHERE c.history_record_id = p_history_id
          )
        ON CONFLICT (history_record_id, position) DO NOTHING;

        -- Fallback: release 2 drops events.rolling_recommendation_context, so the
        -- delete trigger's to_jsonb(OLD) payload no longer carries it. Copy the
        -- live typed row (still present because the archive trigger runs BEFORE
        -- DELETE, before the event_rolling_recommendation_contexts ON DELETE
        -- CASCADE fires) so archiving never loses stored context.
        INSERT INTO public.reader_history_event_rolling_recommendation_contexts (
            history_record_id, schema_version, algorithm_version, control_mode,
            die_size, selected_queue_position, selected_index, selection_method,
            session_timezone, local_hour, selected_thread_last_rating,
            selected_thread_last_activity_at, effort_estimate
        )
        SELECT
            p_history_id,
            c.schema_version, c.algorithm_version, c.control_mode,
            c.die_size, c.selected_queue_position, c.selected_index, c.selection_method,
            c.session_timezone, c.local_hour, c.selected_thread_last_rating,
            c.selected_thread_last_activity_at, c.effort_estimate
        FROM public.event_rolling_recommendation_contexts c
        WHERE c.event_id = (p_row ->> 'id')::integer
          AND NOT EXISTS (
              SELECT 1 FROM public.reader_history_event_rolling_recommendation_contexts x
              WHERE x.history_record_id = p_history_id
          )
        ON CONFLICT (history_record_id) DO NOTHING;

        INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates (
            history_record_id, position, candidate_thread_id
        )
        SELECT
            p_history_id,
            cand.position,
            cand.candidate_thread_id
        FROM public.event_rolling_recommendation_context_candidates cand
        WHERE cand.event_id = (p_row ->> 'id')::integer
          AND EXISTS (
              SELECT 1 FROM public.reader_history_event_rolling_recommendation_contexts c
              WHERE c.history_record_id = p_history_id
          )
        ON CONFLICT (history_record_id, position) DO NOTHING;
    ELSIF p_source_table = 'issue_external_identity_mappings' THEN
        INSERT INTO public.reader_history_issue_mappings (
            history_record_id, reason, archived_at, id, issue_id,
            external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, rejection_reason
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT m.id FROM public.issue_external_identity_mappings m WHERE m.id = (p_row ->> 'id')::integer),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'issue_id')::integer),
            (SELECT e.id FROM public.external_identities e WHERE e.id = (p_row ->> 'external_identity_id')::integer),
            p_row ->> 'status',
            p_row ->> 'evidence_source',
            (p_row ->> 'confidence')::double precision,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz,
            p_row ->> 'rejection_reason'
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'thread_external_series_mappings' THEN
        INSERT INTO public.reader_history_series_mappings (
            history_record_id, reason, archived_at, id, thread_id,
            external_identity_id, status, evidence_source, confidence,
            created_at, updated_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT m.id FROM public.thread_external_series_mappings m WHERE m.id = (p_row ->> 'id')::integer),
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'thread_id')::integer),
            (SELECT e.id FROM public.external_identities e WHERE e.id = (p_row ->> 'external_identity_id')::integer),
            p_row ->> 'status',
            p_row ->> 'evidence_source',
            (p_row ->> 'confidence')::double precision,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'issue_metadata_corrections' THEN
        INSERT INTO public.reader_history_metadata_corrections (
            history_record_id, reason, archived_at, id, issue_id, field_name,
            provider_value, canonical_value, provenance, created_by,
            reverted_at, created_at, updated_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT c.id FROM public.issue_metadata_corrections c WHERE c.id = (p_row ->> 'id')::integer),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'issue_id')::integer),
            p_row ->> 'field_name', p_row ->> 'provider_value',
            p_row ->> 'canonical_value', p_row ->> 'provenance',
            (SELECT u.id FROM public.users u WHERE u.id = (p_row ->> 'created_by')::integer),
            (p_row ->> 'reverted_at')::timestamptz,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'issue_read_operation_items' THEN
        INSERT INTO public.reader_history_read_operation_items (
            history_record_id, reason, archived_at, id, operation_id,
            issue_id, thread_id, issue_number, previous_status,
            previous_read_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (SELECT it.id FROM public.issue_read_operation_items it WHERE it.id = (p_row ->> 'id')::bigint),
            (SELECT op.id FROM public.issue_read_operations op WHERE op.id = (p_row ->> 'operation_id')::bigint),
            (SELECT i.id FROM public.issues i WHERE i.id = (p_row ->> 'issue_id')::integer),
            (SELECT t.id FROM public.threads t WHERE t.id = (p_row ->> 'thread_id')::integer),
            p_row ->> 'issue_number', p_row ->> 'previous_status',
            (p_row ->> 'previous_read_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    END IF;
EXCEPTION WHEN others THEN
    RAISE WARNING 'reader history typed archive skipped % row %: %', p_source_table, p_history_id, SQLERRM;
END;
$$;

