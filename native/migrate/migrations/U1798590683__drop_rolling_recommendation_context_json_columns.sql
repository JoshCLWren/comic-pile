-- #8273 release 2 of 2: drop the rolling recommendation context JSON columns.
--
-- Release 1 (#8287, U1798563259) added the typed tables
-- event_rolling_recommendation_contexts, event_rolling_recommendation_context_candidates,
-- reader_history_event_rolling_recommendation_contexts and
-- reader_history_event_rolling_recommendation_context_candidates, copied every
-- stored JSON value into them, and made archiving and the archive row-json
-- reader dual-write and dual-read the typed copy. The JSON columns stayed as
-- the rollback copy, so #8273 stayed open for this release.
--
-- This migration re-runs the copy so any context written after release 1 has a
-- typed row, refuses to drop while any non-null JSON value lacks a typed row,
-- then drops exactly events.rolling_recommendation_context and
-- reader_history_events_archive.rolling_recommendation_context. The archive
-- writer keeps dual-writing the typed copy from the payload it receives; the
-- archive row-json reader serves the typed copy only. Nothing else.
--
-- Repair (#8305): this migration never applied in production. Its re-copy
-- read control_mode straight from the JSON, but pre-2026-09-18 rows have no
-- control_mode key (see U1798563259): release 1 derived 'legacy' for them,
-- yet re-inserting those rows here tripped the NOT NULL constraint before
-- ON CONFLICT could skip them, failing the production deploy. Derive
-- control_mode exactly as release 1 does, in both re-copies and in the
-- archive writer this migration installs. The re-copies also normalize the
-- double-encoded shape release 1 accepted (#8299) and skip live candidate
-- ids whose thread no longer exists (#8306 prune rule), so rows written or
-- orphaned after release 1 applied cannot fail this migration the same way.

SET LOCAL lock_timeout = '5s';

DO $$
DECLARE
    missing_live bigint := 0;
    missing_archive bigint := 0;
BEGIN
    -- Re-run the release-1 copy: events written after release 1 have no typed
    -- row yet, and ON CONFLICT keeps previously copied rows intact. Accept
    -- every shape release 1 accepted (double-encoded objects, missing
    -- control_mode), and skip live candidate ids whose thread was deleted
    -- after release 1 copied them, as the #8306 prune did before release 1:
    -- re-inserting a dangling id would trip the candidate FK before
    -- ON CONFLICT could skip it.
    INSERT INTO public.event_rolling_recommendation_contexts (
        event_id, schema_version, algorithm_version, control_mode, die_size,
        selected_queue_position, selected_index, selection_method,
        session_timezone, local_hour, selected_thread_last_rating,
        selected_thread_last_activity_at, effort_estimate
    )
    SELECT
        e.id,
        (n.ctx ->> 'schema_version')::integer,
        n.ctx ->> 'algorithm_version',
        COALESCE(
            NULLIF(n.ctx ->> 'control_mode', ''),
            CASE WHEN n.ctx ->> 'algorithm_version' = 'legacy'
                 THEN 'legacy' ELSE 'contextual' END
        ),
        (n.ctx ->> 'die_size')::integer,
        (n.ctx ->> 'selected_queue_position')::integer,
        (n.ctx ->> 'selected_index')::integer,
        n.ctx ->> 'selection_method',
        NULLIF(n.ctx ->> 'session_timezone', ''),
        CASE
            WHEN n.ctx ? 'local_hour'
                 AND jsonb_typeof(n.ctx -> 'local_hour') = 'number'
                THEN (n.ctx ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'selected_thread_last_rating'
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_rating') = 'number'
                THEN (n.ctx ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'selected_thread_last_activity_at'
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_activity_at') = 'string'
                 AND (n.ctx ->> 'selected_thread_last_activity_at') <> ''
                THEN (n.ctx ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'effort_estimate'
                 AND jsonb_typeof(n.ctx -> 'effort_estimate') = 'string'
                THEN n.ctx ->> 'effort_estimate'
            ELSE NULL
        END
    FROM public.events e
    CROSS JOIN LATERAL (
        SELECT CASE
            WHEN jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'string'
                 AND left(ltrim((e.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{'
                THEN ((e.rolling_recommendation_context::jsonb) #>> '{}')::jsonb
            ELSE e.rolling_recommendation_context::jsonb
        END AS ctx
    ) AS n
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(n.ctx) = 'object'
    ON CONFLICT (event_id) DO NOTHING;

    INSERT INTO public.event_rolling_recommendation_context_candidates (
        event_id, position, candidate_thread_id
    )
    SELECT
        e.id,
        (cand.ordinality - 1)::integer,
        (cand.value #>> '{}')::integer
    FROM public.events e
    CROSS JOIN LATERAL (
        SELECT CASE
            WHEN jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'string'
                 AND left(ltrim((e.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{'
                THEN ((e.rolling_recommendation_context::jsonb) #>> '{}')::jsonb
            ELSE e.rolling_recommendation_context::jsonb
        END AS ctx
    ) AS n
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE
            WHEN jsonb_typeof(n.ctx -> 'bounded_candidate_ids') = 'array'
                THEN n.ctx -> 'bounded_candidate_ids'
            ELSE '[]'::jsonb
        END
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(n.ctx) = 'object'
      AND jsonb_typeof(cand.value) = 'number'
      AND EXISTS (
          SELECT 1 FROM public.threads t
          WHERE t.id = (cand.value #>> '{}')::integer
      )
    ON CONFLICT (event_id, position) DO NOTHING;

    INSERT INTO public.reader_history_event_rolling_recommendation_contexts (
        history_record_id, schema_version, algorithm_version, control_mode,
        die_size, selected_queue_position, selected_index, selection_method,
        session_timezone, local_hour, selected_thread_last_rating,
        selected_thread_last_activity_at, effort_estimate
    )
    SELECT
        a.history_record_id,
        (n.ctx ->> 'schema_version')::integer,
        n.ctx ->> 'algorithm_version',
        COALESCE(
            NULLIF(n.ctx ->> 'control_mode', ''),
            CASE WHEN n.ctx ->> 'algorithm_version' = 'legacy'
                 THEN 'legacy' ELSE 'contextual' END
        ),
        (n.ctx ->> 'die_size')::integer,
        (n.ctx ->> 'selected_queue_position')::integer,
        (n.ctx ->> 'selected_index')::integer,
        n.ctx ->> 'selection_method',
        NULLIF(n.ctx ->> 'session_timezone', ''),
        CASE
            WHEN n.ctx ? 'local_hour'
                 AND jsonb_typeof(n.ctx -> 'local_hour') = 'number'
                THEN (n.ctx ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'selected_thread_last_rating'
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_rating') = 'number'
                THEN (n.ctx ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'selected_thread_last_activity_at'
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_activity_at') = 'string'
                 AND (n.ctx ->> 'selected_thread_last_activity_at') <> ''
                THEN (n.ctx ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN n.ctx ? 'effort_estimate'
                 AND jsonb_typeof(n.ctx -> 'effort_estimate') = 'string'
                THEN n.ctx ->> 'effort_estimate'
            ELSE NULL
        END
    FROM public.reader_history_events_archive a
    CROSS JOIN LATERAL (
        SELECT CASE
            WHEN jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'string'
                 AND left(ltrim((a.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{'
                THEN ((a.rolling_recommendation_context::jsonb) #>> '{}')::jsonb
            ELSE a.rolling_recommendation_context::jsonb
        END AS ctx
    ) AS n
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(n.ctx) = 'object'
    ON CONFLICT (history_record_id) DO NOTHING;

    INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates (
        history_record_id, position, candidate_thread_id
    )
    SELECT
        a.history_record_id,
        (cand.ordinality - 1)::integer,
        (cand.value #>> '{}')::integer
    FROM public.reader_history_events_archive a
    CROSS JOIN LATERAL (
        SELECT CASE
            WHEN jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'string'
                 AND left(ltrim((a.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{'
                THEN ((a.rolling_recommendation_context::jsonb) #>> '{}')::jsonb
            ELSE a.rolling_recommendation_context::jsonb
        END AS ctx
    ) AS n
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE
            WHEN jsonb_typeof(n.ctx -> 'bounded_candidate_ids') = 'array'
                THEN n.ctx -> 'bounded_candidate_ids'
            ELSE '[]'::jsonb
        END
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(n.ctx) = 'object'
      AND jsonb_typeof(cand.value) = 'number'
    ON CONFLICT (history_record_id, position) DO NOTHING;

    -- Refuse to drop a non-null JSON value the typed tables do not hold: no
    -- stored context is silently lost by this drop.
    SELECT count(*) INTO missing_live
    FROM public.events e
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1
          FROM public.event_rolling_recommendation_contexts t
          WHERE t.event_id = e.id);
    IF missing_live > 0 THEN
        RAISE EXCEPTION
            'refusing to drop events.rolling_recommendation_context: % live event(s) hold a non-null context with no typed row (#8273); run the copy first',
            missing_live;
    END IF;

    SELECT count(*) INTO missing_archive
    FROM public.reader_history_events_archive a
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(a.rolling_recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1
          FROM public.reader_history_event_rolling_recommendation_contexts t
          WHERE t.history_record_id = a.history_record_id);
    IF missing_archive > 0 THEN
        RAISE EXCEPTION
            'refusing to drop reader_history_events_archive.rolling_recommendation_context: % archive row(s) hold a non-null context with no typed row (#8273); run the copy first',
            missing_archive;
    END IF;
END
$$;

ALTER TABLE public.events DROP COLUMN rolling_recommendation_context;
ALTER TABLE public.reader_history_events_archive DROP COLUMN rolling_recommendation_context;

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
            (p_row ->> 'id')::integer, (p_row ->> 'thread_id')::integer,
            p_row ->> 'issue_number', p_row ->> 'status',
            (p_row ->> 'read_at')::timestamptz,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'position')::integer,
            (p_row ->> 'catalog_issue_id')::bigint,
            (p_row ->> 'merged_into_issue_id')::integer,
            (p_row ->> 'merged_at')::timestamptz,
            p_row ->> 'issue_number_alias',
            (p_row ->> 'global_issue_mapping_id')::integer,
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
            (p_row ->> 'id')::integer, (p_row ->> 'user_id')::integer,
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
            (p_row ->> 'catalog_series_id')::bigint,
            (p_row ->> 'global_series_mapping_id')::integer,
            (p_row ->> 'queue_exclusion_group_id')::integer,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'total_issues')::integer,
            (p_row ->> 'next_unread_issue_id')::integer,
            p_row ->> 'reading_progress'
        ) ON CONFLICT (history_record_id) DO NOTHING;
        INSERT INTO public.reader_history_blocked_thread_ids (
            history_record_id, "position", blocked_thread_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer, (e.value #>> '{}')::integer
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(p_row -> 'blocked_by_thread_ids') = 'array'
                 THEN p_row -> 'blocked_by_thread_ids' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS e(value, ordinality)
        ON CONFLICT (history_record_id, "position") DO NOTHING;
        INSERT INTO public.reader_history_blocked_issue_ids (
            history_record_id, "position", blocked_issue_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer, (e.value #>> '{}')::integer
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
            (p_row ->> 'id')::integer, (p_row ->> 'issue_id')::integer,
            (p_row ->> 'external_identity_id')::integer, p_row ->> 'status',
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
            (p_row ->> 'id')::integer, (p_row ->> 'thread_id')::integer,
            (p_row ->> 'external_identity_id')::integer, p_row ->> 'status',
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
            (p_row ->> 'id')::integer, (p_row ->> 'issue_id')::integer,
            p_row ->> 'field_name', p_row ->> 'provider_value',
            p_row ->> 'canonical_value', p_row ->> 'provenance',
            (p_row ->> 'created_by')::integer,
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
            (p_row ->> 'id')::bigint, (p_row ->> 'operation_id')::bigint,
            (p_row ->> 'issue_id')::integer, (p_row ->> 'thread_id')::integer,
            p_row ->> 'issue_number', p_row ->> 'previous_status',
            (p_row ->> 'previous_read_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    END IF;
EXCEPTION WHEN others THEN
    RAISE WARNING 'reader history typed archive skipped % row %: %', p_source_table, p_history_id, SQLERRM;
END;
$$;

CREATE OR REPLACE FUNCTION public.reader_history_events_row_json(p_history_id bigint)
RETURNS jsonb
LANGUAGE plpgsql
STABLE
AS $$
DECLARE
    result jsonb;
    rolling_ctx jsonb;
BEGIN
    SELECT CASE
        WHEN c.history_record_id IS NULL THEN NULL
        ELSE jsonb_build_object(
            'schema_version', c.schema_version,
            'algorithm_version', c.algorithm_version,
            'control_mode', c.control_mode,
            'die_size', c.die_size,
            'selected_queue_position', c.selected_queue_position,
            'bounded_candidate_ids', COALESCE((
                SELECT jsonb_agg(cc.candidate_thread_id ORDER BY cc.position)
                FROM public.reader_history_event_rolling_recommendation_context_candidates cc
                WHERE cc.history_record_id = c.history_record_id
            ), '[]'::jsonb),
            'selected_index', c.selected_index,
            'selection_method', c.selection_method,
            'session_timezone', c.session_timezone,
            'local_hour', c.local_hour,
            'selected_thread_last_rating', c.selected_thread_last_rating,
            'selected_thread_last_activity_at', to_jsonb(c.selected_thread_last_activity_at),
            'effort_estimate', c.effort_estimate
        )
    END
    INTO rolling_ctx
    FROM public.reader_history_event_rolling_recommendation_contexts c
    WHERE c.history_record_id = p_history_id;

    SELECT jsonb_build_object(
        'id', e.id,
        'type', e.type,
        'timestamp', e."timestamp",
        'die', e.die,
        'result', e.result,
        'selected_thread_id', e.selected_thread_id,
        'selection_method', e.selection_method,
        'rating', e.rating,
        'issues_read', e.issues_read,
        'queue_move', e.queue_move,
        'die_after', e.die_after,
        'thread_id', e.thread_id,
        'issue_id', e.issue_id,
        'issue_number', e.issue_number,
        'recommendation_reason_codes', to_jsonb(e.recommendation_reason_codes),
        'source_roll_event_id', e.source_roll_event_id,
        'recommendation_context', e.recommendation_context,
        'context', e.context,
        'rolling_recommendation_context', rolling_ctx,
        'user_id', e.user_id,
        'linked_roll_event_id', e.linked_roll_event_id,
        'rating_dice_event_id', e.rating_dice_event_id,
        'dice_command_key', e.dice_command_key,
        'issue_command_key', e.issue_command_key,
        'roll_offer_key', e.roll_offer_key,
        'idempotency_key', e.idempotency_key,
        'event_source', e.event_source,
        'undone_by_snapshot_id', e.undone_by_snapshot_id,
        'undo_of_issue_read_operation', e.undo_of_issue_read_operation,
        'session_id', e.session_id,
        'shuffled_count', e.shuffled_count,
        'snoozed_thread_id', e.snoozed_thread_id,
        'face_landings', to_jsonb(e.face_landings),
        'resolving_face', e.resolving_face,
        'direct_face', e.direct_face,
        'reading_bandwidth', e.reading_bandwidth,
        'reading_intent', e.reading_intent,
        'reading_suggested', e.reading_suggested,
        'dice_command_kind', e.dice_command_kind,
        'dice_command_die', e.dice_command_die,
        'dice_command_thread_id', e.dice_command_thread_id,
        'dice_command_issue_id', e.dice_command_issue_id,
        'dice_command_rating', e.dice_command_rating,
        'undo_snapshot_id', e.undo_snapshot_id,
        'automatic_die_after', e.automatic_die_after,
        'repair_action', e.repair_action,
        'repair_prerequisite_id', e.repair_prerequisite_id,
        'repair_list_id', e.repair_list_id,
        'repair_issue_id', e.repair_issue_id
    )
    INTO result
    FROM public.reader_history_events_archive AS e
    WHERE e.history_record_id = $1;
    RETURN result;
END;
$$;

-- Archive events BEFORE DELETE so the live typed rolling recommendation context
-- row (FK ON DELETE CASCADE to events) is still present for the fallback copy in
-- reader_history_archive_typed(). The function already returns OLD for DELETE and
-- V24 used BEFORE DELETE for issues/threads for the same cascade reason.
DROP TRIGGER IF EXISTS tr_events_reader_history_delete ON public.events;
CREATE TRIGGER tr_events_reader_history_delete
BEFORE DELETE ON public.events
FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();
