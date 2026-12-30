-- #8275 (part of): type the remaining events.context keys and backfill.
-- Additive first release: adds typed columns, copies historical values, and
-- leaves events.context / reader_history_events_archive.context in place for
-- rollout compatibility. Reads and writers switch to the typed columns in the
-- same release. The drop is a later release after this path is live and
-- verified; it must refuse on unmapped or mismatched values.
--
-- No JSON id list is introduced. face_landings is a typed integer[] column.

ALTER TABLE public.events
    ADD COLUMN IF NOT EXISTS shuffled_count integer,
    ADD COLUMN IF NOT EXISTS snoozed_thread_id integer,
    ADD COLUMN IF NOT EXISTS face_landings integer[],
    ADD COLUMN IF NOT EXISTS resolving_face integer,
    ADD COLUMN IF NOT EXISTS direct_face integer,
    ADD COLUMN IF NOT EXISTS reading_bandwidth text,
    ADD COLUMN IF NOT EXISTS reading_intent text,
    ADD COLUMN IF NOT EXISTS reading_suggested boolean,
    ADD COLUMN IF NOT EXISTS dice_command_kind text,
    ADD COLUMN IF NOT EXISTS dice_command_die integer,
    ADD COLUMN IF NOT EXISTS dice_command_thread_id integer,
    ADD COLUMN IF NOT EXISTS dice_command_issue_id integer,
    ADD COLUMN IF NOT EXISTS dice_command_rating double precision,
    ADD COLUMN IF NOT EXISTS undo_snapshot_id integer,
    ADD COLUMN IF NOT EXISTS automatic_die_after integer,
    ADD COLUMN IF NOT EXISTS repair_action text,
    ADD COLUMN IF NOT EXISTS repair_prerequisite_id integer,
    ADD COLUMN IF NOT EXISTS repair_list_id integer,
    ADD COLUMN IF NOT EXISTS repair_issue_id integer;

ALTER TABLE public.reader_history_events_archive
    ADD COLUMN IF NOT EXISTS shuffled_count integer,
    ADD COLUMN IF NOT EXISTS snoozed_thread_id integer,
    ADD COLUMN IF NOT EXISTS face_landings integer[],
    ADD COLUMN IF NOT EXISTS resolving_face integer,
    ADD COLUMN IF NOT EXISTS direct_face integer,
    ADD COLUMN IF NOT EXISTS reading_bandwidth text,
    ADD COLUMN IF NOT EXISTS reading_intent text,
    ADD COLUMN IF NOT EXISTS reading_suggested boolean,
    ADD COLUMN IF NOT EXISTS dice_command_kind text,
    ADD COLUMN IF NOT EXISTS dice_command_die integer,
    ADD COLUMN IF NOT EXISTS dice_command_thread_id integer,
    ADD COLUMN IF NOT EXISTS dice_command_issue_id integer,
    ADD COLUMN IF NOT EXISTS dice_command_rating double precision,
    ADD COLUMN IF NOT EXISTS undo_snapshot_id integer,
    ADD COLUMN IF NOT EXISTS automatic_die_after integer,
    ADD COLUMN IF NOT EXISTS repair_action text,
    ADD COLUMN IF NOT EXISTS repair_prerequisite_id integer,
    ADD COLUMN IF NOT EXISTS repair_list_id integer,
    ADD COLUMN IF NOT EXISTS repair_issue_id integer;

-- Backfill events. Only NULL typed columns are filled; invalid/out-of-range
-- values abort rather than being silently discarded.
UPDATE public.events
   SET shuffled_count = (context->>'shuffled')::integer
 WHERE shuffled_count IS NULL
   AND context->>'shuffled' IS NOT NULL;

UPDATE public.events
   SET snoozed_thread_id = (context->>'snoozed_thread_id')::integer
 WHERE snoozed_thread_id IS NULL
   AND context->>'snoozed_thread_id' IS NOT NULL;

UPDATE public.events
   SET face_landings = ARRAY(
       SELECT (value #>> '{}')::integer
       FROM jsonb_array_elements((context::jsonb)->'face_landings') AS value
   )
 WHERE face_landings IS NULL
   AND jsonb_typeof((context::jsonb)->'face_landings') = 'array';

UPDATE public.events
   SET resolving_face = (context->>'resolving_face')::integer
 WHERE resolving_face IS NULL
   AND context->>'resolving_face' IS NOT NULL;

UPDATE public.events
   SET direct_face = (context->>'direct_face')::integer
 WHERE direct_face IS NULL
   AND context->>'direct_face' IS NOT NULL;

UPDATE public.events
   SET reading_bandwidth = context->>'bandwidth'
 WHERE reading_bandwidth IS NULL
   AND context->>'bandwidth' IS NOT NULL;

UPDATE public.events
   SET reading_intent = context->>'intent'
 WHERE reading_intent IS NULL
   AND context->>'intent' IS NOT NULL;

UPDATE public.events
   SET reading_suggested = (context->>'suggested')::boolean
 WHERE reading_suggested IS NULL
   AND context->>'suggested' IS NOT NULL;

UPDATE public.events
   SET dice_command_kind = context #>> '{dice_command,kind}'
 WHERE dice_command_kind IS NULL
   AND context #>> '{dice_command,kind}' IS NOT NULL;

UPDATE public.events
   SET dice_command_die = (context #>> '{dice_command,die}')::integer
 WHERE dice_command_die IS NULL
   AND context #>> '{dice_command,die}' IS NOT NULL;

UPDATE public.events
   SET dice_command_thread_id = (context #>> '{dice_command,thread_id}')::integer
 WHERE dice_command_thread_id IS NULL
   AND context #>> '{dice_command,thread_id}' IS NOT NULL;

UPDATE public.events
   SET dice_command_issue_id = (context #>> '{dice_command,issue_id}')::integer
 WHERE dice_command_issue_id IS NULL
   AND context #>> '{dice_command,issue_id}' IS NOT NULL;

UPDATE public.events
   SET dice_command_rating = (context #>> '{dice_command,rating}')::double precision
 WHERE dice_command_rating IS NULL
   AND context #>> '{dice_command,rating}' IS NOT NULL;

UPDATE public.events
   SET undo_snapshot_id = (context->>'snapshot_id')::integer
 WHERE undo_snapshot_id IS NULL
   AND context->>'snapshot_id' IS NOT NULL;

UPDATE public.events
   SET automatic_die_after = (context->>'automatic_die_after')::integer
 WHERE automatic_die_after IS NULL
   AND context->>'automatic_die_after' IS NOT NULL;

UPDATE public.events
   SET repair_action = context->>'action'
 WHERE repair_action IS NULL
   AND context->>'action' IS NOT NULL;

UPDATE public.events
   SET repair_prerequisite_id = (context->>'prerequisite_id')::integer
 WHERE repair_prerequisite_id IS NULL
   AND context->>'prerequisite_id' IS NOT NULL;

UPDATE public.events
   SET repair_list_id = (context->>'list_id')::integer
 WHERE repair_list_id IS NULL
   AND context->>'list_id' IS NOT NULL;

UPDATE public.events
   SET repair_issue_id = (context->>'issue_id')::integer
 WHERE repair_issue_id IS NULL
   AND context->>'issue_id' IS NOT NULL
   AND context->>'action' IS NOT NULL;

-- Backfill archive rows from archived context JSON (kept for rollout compat).
UPDATE public.reader_history_events_archive
   SET shuffled_count = (context->>'shuffled')::integer
 WHERE shuffled_count IS NULL
   AND context->>'shuffled' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET snoozed_thread_id = (context->>'snoozed_thread_id')::integer
 WHERE snoozed_thread_id IS NULL
   AND context->>'snoozed_thread_id' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET face_landings = ARRAY(
       SELECT (value #>> '{}')::integer
       FROM jsonb_array_elements((context::jsonb)->'face_landings') AS value
   )
 WHERE face_landings IS NULL
   AND jsonb_typeof((context::jsonb)->'face_landings') = 'array';

UPDATE public.reader_history_events_archive
   SET resolving_face = (context->>'resolving_face')::integer
 WHERE resolving_face IS NULL
   AND context->>'resolving_face' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET direct_face = (context->>'direct_face')::integer
 WHERE direct_face IS NULL
   AND context->>'direct_face' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET reading_bandwidth = context->>'bandwidth'
 WHERE reading_bandwidth IS NULL
   AND context->>'bandwidth' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET reading_intent = context->>'intent'
 WHERE reading_intent IS NULL
   AND context->>'intent' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET reading_suggested = (context->>'suggested')::boolean
 WHERE reading_suggested IS NULL
   AND context->>'suggested' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET dice_command_kind = context #>> '{dice_command,kind}'
 WHERE dice_command_kind IS NULL
   AND context #>> '{dice_command,kind}' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET dice_command_die = (context #>> '{dice_command,die}')::integer
 WHERE dice_command_die IS NULL
   AND context #>> '{dice_command,die}' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET dice_command_thread_id = (context #>> '{dice_command,thread_id}')::integer
 WHERE dice_command_thread_id IS NULL
   AND context #>> '{dice_command,thread_id}' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET dice_command_issue_id = (context #>> '{dice_command,issue_id}')::integer
 WHERE dice_command_issue_id IS NULL
   AND context #>> '{dice_command,issue_id}' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET dice_command_rating = (context #>> '{dice_command,rating}')::double precision
 WHERE dice_command_rating IS NULL
   AND context #>> '{dice_command,rating}' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET undo_snapshot_id = (context->>'snapshot_id')::integer
 WHERE undo_snapshot_id IS NULL
   AND context->>'snapshot_id' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET automatic_die_after = (context->>'automatic_die_after')::integer
 WHERE automatic_die_after IS NULL
   AND context->>'automatic_die_after' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET repair_action = context->>'action'
 WHERE repair_action IS NULL
   AND context->>'action' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET repair_prerequisite_id = (context->>'prerequisite_id')::integer
 WHERE repair_prerequisite_id IS NULL
   AND context->>'prerequisite_id' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET repair_list_id = (context->>'list_id')::integer
 WHERE repair_list_id IS NULL
   AND context->>'list_id' IS NOT NULL;

UPDATE public.reader_history_events_archive
   SET repair_issue_id = (context->>'issue_id')::integer
 WHERE repair_issue_id IS NULL
   AND context->>'issue_id' IS NOT NULL
   AND context->>'action' IS NOT NULL;

-- Update the typed archive writer to carry the new columns. Preserve all
-- existing columns and sibling typed fields.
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
            recommendation_context, context, rolling_recommendation_context,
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
            (p_row -> 'rolling_recommendation_context')::json,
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
            (p_row -> 'rolling_recommendation_context') ->> 'control_mode',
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
          AND jsonb_typeof((p_row -> 'rolling_recommendation_context') -> 'control_mode') = 'string'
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
        'rolling_recommendation_context', COALESCE(rolling_ctx, e.rolling_recommendation_context::jsonb),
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

-- The new typed id columns are historical context references (the referenced
-- rows may be deleted while the event remains as history). Keep them as
-- explicitly owned debt until the FK-on-history decision lands under #8275.
COMMENT ON COLUMN public.events.snoozed_thread_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.dice_command_thread_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.dice_command_issue_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.undo_snapshot_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.repair_prerequisite_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.repair_list_id IS 'legacy: #8275';
COMMENT ON COLUMN public.events.repair_issue_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS 'legacy: #8275';
COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS 'legacy: #8275';

-- The events row now carries the typed context columns. Update the archive
-- row validator so archived rows with these keys are accepted.
CREATE OR REPLACE FUNCTION public.reader_history_row_valid(p_source_table text, p_row jsonb)
RETURNS boolean
LANGUAGE plpgsql
IMMUTABLE
AS $$
DECLARE
    keys text[];
    kinds text[];
    k text;
    i integer;
BEGIN
    IF p_row IS NULL OR jsonb_typeof(p_row) <> 'object' THEN
        RETURN false;
    END IF;
    CASE p_source_table
        WHEN 'issues' THEN
            keys := ARRAY[
                'id', 'thread_id', 'issue_number', 'status', 'read_at',
                'created_at', 'position', 'catalog_issue_id',
                'merged_into_issue_id', 'merged_at', 'issue_number_alias',
                'global_issue_mapping_id', 'on_sale_date'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'time', 'time', 'int',
                'bigint', 'int', 'time', 'string', 'int', 'date'
            ];
        WHEN 'threads' THEN
            keys := ARRAY[
                'id', 'user_id', 'title', 'format', 'status', 'queue_position',
                'queue_position_is_manual', 'queue_order_key', 'is_blocked',
                'issues_remaining', 'publishing_run_complete', 'notes',
                'is_test', 'last_rating', 'last_activity_at',
                'catalog_series_id', 'global_series_mapping_id',
                'queue_exclusion_group_id', 'created_at', 'total_issues',
                'next_unread_issue_id', 'reading_progress',
                'blocked_by_thread_ids', 'blocked_by_issue_ids',
                'manual_creator_credits'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'string', 'int', 'bool',
                'bigint', 'bool', 'int', 'bool', 'string', 'bool', 'float',
                'time', 'bigint', 'int', 'int', 'time', 'int', 'int', 'string',
                'int_array', 'int_array', 'credits'
            ];
        WHEN 'events' THEN
            keys := ARRAY[
                'id', 'type', 'timestamp', 'die', 'result', 'selected_thread_id',
                'selection_method', 'rating', 'issues_read', 'queue_move',
                'die_after', 'thread_id', 'issue_id', 'issue_number',
                'recommendation_reason_codes', 'source_roll_event_id',
                'recommendation_context', 'context',
                'rolling_recommendation_context', 'user_id',
                'linked_roll_event_id', 'rating_dice_event_id',
                'dice_command_key', 'issue_command_key', 'roll_offer_key',
                'idempotency_key', 'event_source', 'undone_by_snapshot_id',
                'undo_of_issue_read_operation', 'session_id',
                'shuffled_count', 'snoozed_thread_id', 'face_landings',
                'resolving_face', 'direct_face', 'reading_bandwidth',
                'reading_intent', 'reading_suggested', 'dice_command_kind',
                'dice_command_die', 'dice_command_thread_id',
                'dice_command_issue_id', 'dice_command_rating',
                'undo_snapshot_id', 'automatic_die_after', 'repair_action',
                'repair_prerequisite_id', 'repair_list_id', 'repair_issue_id'
            ];
            kinds := ARRAY[
                'int', 'string', 'time', 'int', 'int', 'int', 'string',
                'float', 'int', 'string', 'int', 'int', 'int', 'string',
                'string_array', 'int', 'json', 'json', 'json', 'int', 'int',
                'int', 'string', 'string', 'string', 'string', 'string', 'int',
                'bigint', 'int',
                'int', 'int', 'int_array',
                'int', 'int', 'string',
                'string', 'bool', 'string',
                'int', 'int',
                'int', 'float',
                'int', 'int', 'string',
                'int', 'int', 'int'
            ];
        WHEN 'issue_external_identity_mappings' THEN
            keys := ARRAY[
                'id', 'issue_id', 'external_identity_id', 'status',
                'evidence_source', 'confidence', 'created_at', 'updated_at',
                'rejection_reason', 'evidence_json'
            ];
            kinds := ARRAY[
                'int', 'int', 'int', 'string', 'string', 'float', 'time',
                'time', 'string', 'json'
            ];
        WHEN 'thread_external_series_mappings' THEN
            keys := ARRAY[
                'id', 'thread_id', 'external_identity_id', 'status',
                'evidence_source', 'confidence', 'created_at', 'updated_at'
            ];
            kinds := ARRAY[
                'int', 'int', 'int', 'string', 'string', 'float', 'time', 'time'
            ];
        WHEN 'issue_metadata_corrections' THEN
            keys := ARRAY[
                'id', 'issue_id', 'field_name', 'provider_value',
                'canonical_value', 'provenance', 'created_by', 'reverted_at',
                'created_at', 'updated_at'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'string', 'string', 'int',
                'time', 'time', 'time'
            ];
        WHEN 'issue_read_operation_items' THEN
            keys := ARRAY[
                'id', 'operation_id', 'issue_id', 'thread_id', 'issue_number',
                'previous_status', 'previous_read_at'
            ];
            kinds := ARRAY[
                'bigint', 'bigint', 'int', 'int', 'string', 'string', 'time'
            ];
        ELSE
            RETURN false;
    END CASE;

    FOR k IN SELECT jsonb_object_keys(p_row) LOOP
        IF NOT (k = ANY (keys)) THEN
            RETURN false;
        END IF;
    END LOOP;
    FOR i IN 1..cardinality(keys) LOOP
        IF p_row ? keys[i]
           AND NOT public.reader_history_value_ok(p_row -> keys[i], kinds[i]) THEN
            RETURN false;
        END IF;
    END LOOP;

    CASE p_source_table
        WHEN 'issues' THEN
            IF p_row ? 'status'
               AND (p_row ->> 'status') NOT IN ('read', 'unread') THEN
                RETURN false;
            END IF;
        WHEN 'threads' THEN
            IF p_row ? 'status'
               AND (p_row ->> 'status') NOT IN ('active', 'completed', 'excluded') THEN
                RETURN false;
            END IF;
        WHEN 'events' THEN
            IF p_row ? 'type' AND (p_row ->> 'type') NOT IN (
                'roll', 'rate', 'snooze', 'unsnooze', 'manual_die', 'reset_dice',
                'dismiss', 'undo', 'rolled_but_skipped', 'unskip', 'shuffle',
                'reorder', 'delete', 'issue_read', 'issue_unread',
                'issue_command', 'issue_deleted', 'issues_created',
                'session_mode', 'reading_mode', 'reading_graph_repair'
            ) THEN
                RETURN false;
            END IF;
        WHEN 'issue_external_identity_mappings', 'thread_external_series_mappings' THEN
            IF p_row ? 'status' AND (p_row ->> 'status') NOT IN (
                'unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'
            ) THEN
                RETURN false;
            END IF;
            IF p_row ? 'confidence' AND (p_row ->> 'confidence') IS NOT NULL
               AND ((p_row ->> 'confidence')::double precision < 0
                    OR (p_row ->> 'confidence')::double precision > 1) THEN
                RETURN false;
            END IF;
        WHEN 'issue_read_operation_items' THEN
            IF p_row ? 'previous_status'
               AND (p_row ->> 'previous_status') NOT IN ('read', 'unread') THEN
                RETURN false;
            END IF;
        ELSE
            NULL;
    END CASE;
    RETURN true;
END;
$$;
