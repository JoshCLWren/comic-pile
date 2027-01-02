-- #8272 release 2 of 2: drop the recommendation context JSON columns.
--
-- Release 1 (#8363, U1798775356) added event_recommendation_contexts,
-- event_recommendation_context_candidate_weights and their reader_history_*
-- twins, copied every stored JSON value into them, and made archiving
-- dual-write and dual-read the typed copy. The JSON columns stayed as the
-- rollback copy.
--
-- This migration rebuilds the JSON from the typed rows and refuses to drop
-- while any stored value has no typed row or rebuilds differently. An unknown
-- key, a changed value and a missing weight all show up as a difference. The
-- one expected difference is a link to a thread or issue that has since been
-- deleted: the typed foreign keys (#8399, #8400, #8401) clear those, and a
-- deleted thread's weight leaves the live list. Then it drops exactly
-- events.recommendation_context and
-- reader_history_events_archive.recommendation_context, and replaces the three
-- archive functions that named them. Nothing else.
--
-- The replaced row_json also converts its doubles through text. The release 1
-- float8-to-numeric cast kept 15 digits, so 0.30000000000000004 read back as
-- 0.3; with the JSON copy gone that rebuild is the only archive reader.

SET LOCAL lock_timeout = '5s';
-- The rebuilt numbers must print the shortest exact form of each double.
SET LOCAL extra_float_digits = 1;

DO $$
DECLARE
    bad_count bigint;
    bad_rows text;
BEGIN
    WITH stored AS (
        SELECT 'events' AS source, e.id::bigint AS id, e.recommendation_context::jsonb AS raw
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
        UNION ALL
        SELECT 'archive', a.history_record_id, a.recommendation_context::jsonb
        FROM public.reader_history_events_archive a
        WHERE a.recommendation_context IS NOT NULL
    ), normalized AS (
        -- Same string-wrapped handling as the release 1 copy.
        SELECT source, id,
            CASE
                WHEN jsonb_typeof(raw) = 'string' AND left(ltrim(raw #>> '{}'), 1) = '{'
                    THEN (raw #>> '{}')::jsonb
                ELSE raw
            END AS ctx
        FROM stored
    ), expected AS (
        SELECT n.source, n.id,
            n.ctx
            || jsonb_build_object('selected_candidate',
                (n.ctx -> 'selected_candidate')
                || CASE WHEN NOT EXISTS (
                        SELECT 1 FROM public.threads t
                        WHERE t.id = (n.ctx #>> '{selected_candidate,thread_id}')::numeric::integer
                    ) THEN '{"thread_id": null}'::jsonb ELSE '{}'::jsonb END
                || CASE WHEN NOT EXISTS (
                        SELECT 1 FROM public.issues i
                        WHERE i.id = (n.ctx #>> '{selected_candidate,issue_id}')::numeric::integer
                    ) THEN '{"issue_id": null}'::jsonb ELSE '{}'::jsonb END)
            || CASE WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array' THEN
                jsonb_build_object('candidate_weights', COALESCE((
                    SELECT jsonb_agg(
                        CASE WHEN live.id IS NULL
                             THEN w.value || '{"candidate_id": null}'::jsonb
                             ELSE w.value END
                        ORDER BY w.ordinality)
                    FROM jsonb_array_elements(n.ctx -> 'candidate_weights')
                        WITH ORDINALITY AS w(value, ordinality)
                    LEFT JOIN public.threads live
                        ON live.id = (w.value ->> 'candidate_id')::numeric::integer
                    -- A live event loses a deleted thread's weight; the archive keeps it.
                    WHERE n.source = 'archive' OR live.id IS NOT NULL
                ), '[]'::jsonb))
               ELSE '{}'::jsonb END AS ctx
        FROM normalized n
        WHERE jsonb_typeof(n.ctx) <> 'null'
    ), typed AS (
        SELECT 'events' AS source, c.event_id::bigint AS id, to_jsonb(c) AS c, w.list AS weights
        FROM public.event_recommendation_contexts c
        LEFT JOIN (
            SELECT event_id, jsonb_agg(jsonb_build_object(
                'candidate_id', candidate_id, 'weight', weight,
                'reasons', reasons, 'factors', factors) ORDER BY position) AS list
            FROM public.event_recommendation_context_candidate_weights
            GROUP BY event_id
        ) w ON w.event_id = c.event_id
        UNION ALL
        SELECT 'archive', c.history_record_id, to_jsonb(c), w.list
        FROM public.reader_history_event_recommendation_contexts c
        LEFT JOIN (
            SELECT history_record_id, jsonb_agg(jsonb_build_object(
                'candidate_id', candidate_id, 'weight', weight,
                'reasons', reasons, 'factors', factors) ORDER BY position) AS list
            FROM public.reader_history_event_recommendation_context_candidate_weights
            GROUP BY history_record_id
        ) w ON w.history_record_id = c.history_record_id
    ), rebuilt AS (
        SELECT t.source, t.id,
            jsonb_build_object(
                'context_version', t.c -> 'context_version',
                'selected_candidate',
                jsonb_build_object('thread_id', t.c -> 'sc_thread_id', 'issue_id', t.c -> 'sc_issue_id')
                || COALESCE((
                    SELECT jsonb_object_agg(k, t.c -> ('sc_' || k))
                    FROM unnest(ARRAY['issue_number', 'effort_minutes', 'effort_band',
                        'effort_source', 'effort_confidence', 'effort_sample_count']) AS k
                    WHERE (t.c ->> ('sc_has_' || k))::boolean
                ), '{}'::jsonb)
            )
            || CASE WHEN (t.c ->> 'has_candidate_weights')::boolean THEN
                jsonb_build_object('candidate_weights',
                    CASE WHEN (t.c ->> 'candidate_weights_is_null')::boolean
                         THEN 'null'::jsonb ELSE COALESCE(t.weights, '[]'::jsonb) END)
               ELSE '{}'::jsonb END
            || COALESCE((
                SELECT jsonb_object_agg(k, t.c -> k)
                FROM unnest(ARRAY['selected_weight', 'bandwidth', 'bandwidth_source',
                    'bandwidth_confidence', 'random_bypass', 'balanced_neutrality',
                    'algorithm_version', 'control_mode']) AS k
                WHERE (t.c ->> ('has_' || k))::boolean
            ), '{}'::jsonb) AS ctx
        FROM typed t
    ), bad AS (
        SELECT e.source || ':' || e.id AS row_name
        FROM expected e
        LEFT JOIN rebuilt r ON r.source = e.source AND r.id = e.id
        WHERE r.ctx IS DISTINCT FROM e.ctx
    )
    SELECT count(*), array_to_string((array_agg(row_name ORDER BY row_name))[1:5], ', ')
    INTO bad_count, bad_rows
    FROM bad;

    IF bad_count > 0 THEN
        RAISE EXCEPTION 'recommendation_context drop refused: % stored values have no matching typed copy (first: %); nothing was dropped', bad_count, bad_rows;
    END IF;
END
$$;

ALTER TABLE public.events DROP COLUMN recommendation_context;
ALTER TABLE public.reader_history_events_archive DROP COLUMN recommendation_context;

CREATE OR REPLACE FUNCTION public.reader_history_archive_typed(p_history_id bigint, p_source_table text, p_reason text, p_archived_at timestamp with time zone, p_row jsonb)
 RETURNS void
 LANGUAGE plpgsql
 SECURITY DEFINER
 SET search_path TO 'pg_catalog', 'public'
AS $function$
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
            context,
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
$function$;

CREATE OR REPLACE FUNCTION public.reader_history_events_archive_immutable()
 RETURNS trigger
 LANGUAGE plpgsql
AS $function$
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
$function$;

CREATE OR REPLACE FUNCTION public.reader_history_events_row_json(p_history_id bigint)
 RETURNS jsonb
 LANGUAGE plpgsql
 STABLE
AS $function$
DECLARE
    result jsonb;
    rolling_ctx jsonb;
    rec_ctx jsonb;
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

    SELECT CASE
        WHEN c.history_record_id IS NULL THEN NULL
        ELSE (
            jsonb_build_object(
                'context_version', c.context_version,
                'selected_candidate', jsonb_build_object(
                    'thread_id', c.sc_thread_id,
                    'issue_id', c.sc_issue_id,
                    'issue_number', to_jsonb(c.sc_issue_number),
                    'effort_minutes', to_jsonb((c.sc_effort_minutes::text::numeric) + 0.0),
                    'effort_band', to_jsonb(c.sc_effort_band),
                    'effort_source', to_jsonb(c.sc_effort_source),
                    'effort_confidence', to_jsonb((c.sc_effort_confidence::text::numeric) + 0.0),
                    'effort_sample_count', to_jsonb(c.sc_effort_sample_count)
                )
            )
            || CASE WHEN c.has_candidate_weights THEN
                jsonb_build_object('candidate_weights', CASE WHEN c.candidate_weights_is_null THEN 'null'::jsonb ELSE COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'candidate_id', cw.candidate_id,
                        'weight', to_jsonb((cw.weight::text::numeric) + 0.0),
                        'reasons', to_jsonb(cw.reasons),
                        'factors', to_jsonb(cw.factors)
                    ) ORDER BY cw.position)
                    FROM public.reader_history_event_recommendation_context_candidate_weights cw
                    WHERE cw.history_record_id = c.history_record_id
                ), '[]'::jsonb) END)
               ELSE '{}'::jsonb END
            || CASE WHEN c.has_selected_weight THEN jsonb_build_object('selected_weight', to_jsonb((c.selected_weight::text::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth THEN jsonb_build_object('bandwidth', to_jsonb(c.bandwidth)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_source THEN jsonb_build_object('bandwidth_source', to_jsonb(c.bandwidth_source)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_confidence THEN jsonb_build_object('bandwidth_confidence', to_jsonb((c.bandwidth_confidence::text::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_random_bypass THEN jsonb_build_object('random_bypass', to_jsonb(c.random_bypass)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_balanced_neutrality THEN jsonb_build_object('balanced_neutrality', to_jsonb(c.balanced_neutrality)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_algorithm_version THEN jsonb_build_object('algorithm_version', to_jsonb(c.algorithm_version)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_control_mode THEN jsonb_build_object('control_mode', to_jsonb(c.control_mode)) ELSE '{}'::jsonb END
        )
    END
    INTO rec_ctx
    FROM public.reader_history_event_recommendation_contexts c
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
        'recommendation_context', rec_ctx,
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
$function$;
