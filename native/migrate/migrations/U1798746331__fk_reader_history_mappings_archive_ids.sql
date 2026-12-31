-- #7598 (issue #8314): reader_history_issue_mappings and
-- reader_history_series_mappings archive id columns are real foreign keys.
-- These typed archive rows are insert-only snapshots that must survive deletion
-- of the referenced live rows, so every link uses ON DELETE SET NULL: the
-- archive row is kept and only the link is dropped.
-- Column semantics (mirror of the live mapping rows):
--   reader_history_issue_mappings.id                  -> issue_external_identity_mappings(id)
--   reader_history_issue_mappings.issue_id            -> issues(id)
--   reader_history_issue_mappings.external_identity_id -> external_identities(id)
--   reader_history_series_mappings.id                 -> thread_external_series_mappings(id)
--   reader_history_series_mappings.thread_id          -> threads(id)
--   reader_history_series_mappings.external_identity_id -> external_identities(id)
-- The legacy: #7598 comments on these columns are removed.

LOCK TABLE public.reader_history_issue_mappings IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_series_mappings IN SHARE ROW EXCLUSIVE MODE;

-- Null dangling links in existing archive rows so the new foreign keys can be
-- added without violating them. No archive row is deleted.

DO $$
DECLARE
    v_issue_mappings_id bigint;
    v_issue_mappings_issue_id bigint;
    v_issue_mappings_external_identity_id bigint;
    v_series_mappings_id bigint;
    v_series_mappings_thread_id bigint;
    v_series_mappings_external_identity_id bigint;
BEGIN
    PERFORM set_config('comic_pile.reader_history_maintenance', 'on', true);
    UPDATE public.reader_history_issue_mappings r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issue_external_identity_mappings t WHERE t.id = r.id);
    GET DIAGNOSTICS v_issue_mappings_id = ROW_COUNT;
    UPDATE public.reader_history_issue_mappings r
       SET issue_id = NULL
     WHERE r.issue_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues t WHERE t.id = r.issue_id);
    GET DIAGNOSTICS v_issue_mappings_issue_id = ROW_COUNT;
    UPDATE public.reader_history_issue_mappings r
       SET external_identity_id = NULL
     WHERE r.external_identity_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.external_identities t WHERE t.id = r.external_identity_id);
    GET DIAGNOSTICS v_issue_mappings_external_identity_id = ROW_COUNT;
    UPDATE public.reader_history_series_mappings r
       SET id = NULL
     WHERE r.id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.thread_external_series_mappings t WHERE t.id = r.id);
    GET DIAGNOSTICS v_series_mappings_id = ROW_COUNT;
    UPDATE public.reader_history_series_mappings r
       SET thread_id = NULL
     WHERE r.thread_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = r.thread_id);
    GET DIAGNOSTICS v_series_mappings_thread_id = ROW_COUNT;
    UPDATE public.reader_history_series_mappings r
       SET external_identity_id = NULL
     WHERE r.external_identity_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.external_identities t WHERE t.id = r.external_identity_id);
    GET DIAGNOSTICS v_series_mappings_external_identity_id = ROW_COUNT;
    PERFORM set_config('comic_pile.reader_history_maintenance', '', true);
    RAISE NOTICE 'reader_history mapping archives unlinked: % issue_mappings.id, % issue_mappings.issue_id, % issue_mappings.external_identity_id, % series_mappings.id, % series_mappings.thread_id, % series_mappings.external_identity_id',
        v_issue_mappings_id, v_issue_mappings_issue_id, v_issue_mappings_external_identity_id,
        v_series_mappings_id, v_series_mappings_thread_id, v_series_mappings_external_identity_id;
END
$$;

-- Link columns may only move from a value to NULL when every other column is
-- unchanged: ON DELETE SET NULL performs exactly such updates when a live row
-- is deleted, and the trigger cannot distinguish an FK-driven nullification
-- from ordinary DML.

CREATE OR REPLACE FUNCTION public.reader_history_issue_mappings_immutable()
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
       AND NEW.status IS NOT DISTINCT FROM OLD.status
       AND NEW.evidence_source IS NOT DISTINCT FROM OLD.evidence_source
       AND NEW.confidence IS NOT DISTINCT FROM OLD.confidence
       AND NEW.created_at IS NOT DISTINCT FROM OLD.created_at
       AND NEW.updated_at IS NOT DISTINCT FROM OLD.updated_at
       AND NEW.rejection_reason IS NOT DISTINCT FROM OLD.rejection_reason
       AND NEW.evidence_json IS NOT DISTINCT FROM OLD.evidence_json
       AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
       AND (NEW.issue_id IS NOT DISTINCT FROM OLD.issue_id OR (OLD.issue_id IS NOT NULL AND NEW.issue_id IS NULL))
       AND (NEW.external_identity_id IS NOT DISTINCT FROM OLD.external_identity_id OR (OLD.external_identity_id IS NOT NULL AND NEW.external_identity_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_issue_mappings_immutable ON public.reader_history_issue_mappings;
CREATE TRIGGER tr_reader_history_issue_mappings_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_issue_mappings
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_issue_mappings_immutable();

CREATE OR REPLACE FUNCTION public.reader_history_series_mappings_immutable()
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
       AND NEW.status IS NOT DISTINCT FROM OLD.status
       AND NEW.evidence_source IS NOT DISTINCT FROM OLD.evidence_source
       AND NEW.confidence IS NOT DISTINCT FROM OLD.confidence
       AND NEW.created_at IS NOT DISTINCT FROM OLD.created_at
       AND NEW.updated_at IS NOT DISTINCT FROM OLD.updated_at
       AND (NEW.id IS NOT DISTINCT FROM OLD.id OR (OLD.id IS NOT NULL AND NEW.id IS NULL))
       AND (NEW.thread_id IS NOT DISTINCT FROM OLD.thread_id OR (OLD.thread_id IS NOT NULL AND NEW.thread_id IS NULL))
       AND (NEW.external_identity_id IS NOT DISTINCT FROM OLD.external_identity_id OR (OLD.external_identity_id IS NOT NULL AND NEW.external_identity_id IS NULL))
    THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DROP TRIGGER tr_reader_history_series_mappings_immutable ON public.reader_history_series_mappings;
CREATE TRIGGER tr_reader_history_series_mappings_immutable
    BEFORE UPDATE OR DELETE ON public.reader_history_series_mappings
    FOR EACH ROW EXECUTE FUNCTION public.reader_history_series_mappings_immutable();

ALTER TABLE public.reader_history_issue_mappings
    ADD CONSTRAINT reader_history_issue_mappings_id_fkey
        FOREIGN KEY (id) REFERENCES public.issue_external_identity_mappings(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issue_mappings_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issue_mappings_external_identity_id_fkey
        FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_series_mappings
    ADD CONSTRAINT reader_history_series_mappings_id_fkey
        FOREIGN KEY (id) REFERENCES public.thread_external_series_mappings(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_series_mappings_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_series_mappings_external_identity_id_fkey
        FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_issue_mappings_id_fk
    ON public.reader_history_issue_mappings(id);
CREATE INDEX ix_reader_history_issue_mappings_issue_id_fk
    ON public.reader_history_issue_mappings(issue_id);
CREATE INDEX ix_reader_history_issue_mappings_external_identity_id_fk
    ON public.reader_history_issue_mappings(external_identity_id);
CREATE INDEX ix_reader_history_series_mappings_id_fk
    ON public.reader_history_series_mappings(id);
CREATE INDEX ix_reader_history_series_mappings_thread_id_fk
    ON public.reader_history_series_mappings(thread_id);
CREATE INDEX ix_reader_history_series_mappings_external_identity_id_fk
    ON public.reader_history_series_mappings(external_identity_id);

COMMENT ON COLUMN public.reader_history_issue_mappings.id IS NULL;
COMMENT ON COLUMN public.reader_history_issue_mappings.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_issue_mappings.external_identity_id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.external_identity_id IS NULL;

-- The typed archive writer keeps a link only when its target row exists;
-- dangling snapshot values are nulled instead of violating the new foreign
-- keys. All six small archive tables are guarded here so the later
-- corrections/read-items and blocked-id FK migrations can add their
-- constraints without another writer rewrite.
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
            (p_row ->> 'id')::integer, p_row ->> 'type',
            (p_row ->> 'timestamp')::timestamptz,
            (p_row ->> 'die')::integer, (p_row ->> 'result')::integer,
            (p_row ->> 'selected_thread_id')::integer,
            p_row ->> 'selection_method',
            (p_row ->> 'rating')::double precision,
            (p_row ->> 'issues_read')::integer, p_row ->> 'queue_move',
            (p_row ->> 'die_after')::integer, (p_row ->> 'thread_id')::integer,
            (p_row ->> 'issue_id')::integer, p_row ->> 'issue_number',
            CASE WHEN jsonb_typeof(p_row -> 'recommendation_reason_codes') = 'array'
                 THEN ARRAY(SELECT jsonb_array_elements_text(p_row -> 'recommendation_reason_codes'))
                 ELSE NULL END,
            (p_row ->> 'source_roll_event_id')::integer,
            (p_row -> 'recommendation_context')::json,
            (p_row -> 'context')::json,
            (p_row ->> 'user_id')::integer,
            (p_row ->> 'linked_roll_event_id')::integer,
            (p_row ->> 'rating_dice_event_id')::integer,
            p_row ->> 'dice_command_key', p_row ->> 'issue_command_key',
            p_row ->> 'roll_offer_key', p_row ->> 'idempotency_key',
            p_row ->> 'event_source',
            (p_row ->> 'undone_by_snapshot_id')::integer,
            (p_row ->> 'undo_of_issue_read_operation')::bigint,
            (p_row ->> 'session_id')::integer,
            (p_row ->> 'shuffled_count')::integer,
            (p_row ->> 'snoozed_thread_id')::integer,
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
            (p_row ->> 'dice_command_thread_id')::integer,
            (p_row ->> 'dice_command_issue_id')::integer,
            (p_row ->> 'dice_command_rating')::double precision,
            (p_row ->> 'undo_snapshot_id')::integer,
            (p_row ->> 'automatic_die_after')::integer,
            p_row ->> 'repair_action',
            (p_row ->> 'repair_prerequisite_id')::integer,
            (p_row ->> 'repair_list_id')::integer,
            (p_row ->> 'repair_issue_id')::integer
        ) ON CONFLICT (history_record_id) DO NOTHING;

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
            created_at, updated_at, rejection_reason, evidence_json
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
            p_row ->> 'rejection_reason',
            (p_row -> 'evidence_json')::json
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
