-- #8272 release 1 of 2: typed storage for recommendation context.
--
-- Additive only (owner rule 2026-12-29): create typed tables, copy every stored
-- JSON value into them, and dual-write / dual-read them from the archive
-- functions. The JSON columns stay as the rollback copy until release 2 drops
-- them. No existing row is updated or deleted.
--
-- Source shape (retired Python app, roll_service._build_recommendation_context,
-- projected by recommendation_explanation.project_recommendation_context):
--   bandwidth: text
--   intent: text
--   taste_bank_factors: list[{code: text, detail: text | null}]
--   primary_score: {code: text, value: float | null}
--   affinity_notes: list[text]
--   selection_method: text
--
-- Retention: both live tables cascade from events -> context -> factors/notes,
-- so no separate purge path is needed. Archive tables cascade from
-- reader_history_records.
--
-- Archive id rule (V24): archived rows name deleted live rows and stay plain
-- columns with a legacy marker, not foreign keys.

CREATE TABLE IF NOT EXISTS public.event_recommendation_contexts (
    event_id integer PRIMARY KEY
        REFERENCES public.events(id) ON DELETE CASCADE,
    bandwidth text NOT NULL,
    intent text NOT NULL,
    selection_method text NOT NULL,
    primary_score_code text NOT NULL,
    primary_score_value double precision
);

CREATE TABLE IF NOT EXISTS public.event_recommendation_context_taste_bank_factors (
    event_id integer NOT NULL,
    position integer NOT NULL,
    code text NOT NULL,
    detail text,
    CONSTRAINT event_recommendation_context_taste_bank_factors_pkey
        PRIMARY KEY (event_id, position),
    CONSTRAINT event_recommendation_context_taste_bank_factors_event_id_fkey
        FOREIGN KEY (event_id)
        REFERENCES public.event_recommendation_contexts(event_id)
        ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS public.event_recommendation_context_affinity_notes (
    event_id integer NOT NULL,
    position integer NOT NULL,
    note text NOT NULL,
    CONSTRAINT event_recommendation_context_affinity_notes_pkey
        PRIMARY KEY (event_id, position),
    CONSTRAINT event_recommendation_context_affinity_notes_event_id_fkey
        FOREIGN KEY (event_id)
        REFERENCES public.event_recommendation_contexts(event_id)
        ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_contexts (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records(id) ON DELETE CASCADE,
    bandwidth text NOT NULL,
    intent text NOT NULL,
    selection_method text NOT NULL,
    primary_score_code text NOT NULL,
    primary_score_value double precision
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_context_taste_bank_factors (
    history_record_id bigint NOT NULL,
    position integer NOT NULL,
    code text NOT NULL,
    detail text,
    CONSTRAINT reader_history_event_rec_ctx_tbf_pkey
        PRIMARY KEY (history_record_id, position),
    CONSTRAINT reader_history_event_rec_ctx_tbf_record_fkey
        FOREIGN KEY (history_record_id)
        REFERENCES public.reader_history_event_recommendation_contexts(history_record_id)
        ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_context_affinity_notes (
    history_record_id bigint NOT NULL,
    position integer NOT NULL,
    note text NOT NULL,
    CONSTRAINT reader_history_event_rec_ctx_an_pkey
        PRIMARY KEY (history_record_id, position),
    CONSTRAINT reader_history_event_rec_ctx_an_record_fkey
        FOREIGN KEY (history_record_id)
        REFERENCES public.reader_history_event_recommendation_contexts(history_record_id)
        ON DELETE CASCADE
);

COMMENT ON COLUMN public.event_recommendation_contexts.event_id IS 'legacy: #7590';
COMMENT ON COLUMN public.reader_history_event_recommendation_contexts.history_record_id IS 'legacy: #7590';

DO $$
DECLARE
    bad_live_count bigint;
    bad_archive_count bigint;
    copied_live bigint := 0;
    copied_archive bigint := 0;
BEGIN
    -- Refuse to silently drop any live JSON value that does not match the
    -- pinned shape. SQL NULL and the JSON value null both mean "no context".
    SELECT count(*) INTO bad_live_count
    FROM public.events e
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) <> 'null'
      AND (
        jsonb_typeof(e.recommendation_context::jsonb) <> 'object'
        OR NOT ((e.recommendation_context::jsonb) ? 'bandwidth')
        OR NOT ((e.recommendation_context::jsonb) ? 'intent')
        OR NOT ((e.recommendation_context::jsonb) ? 'selection_method')
        OR NOT ((e.recommendation_context::jsonb) ? 'taste_bank_factors')
        OR NOT ((e.recommendation_context::jsonb) ? 'primary_score')
        OR NOT ((e.recommendation_context::jsonb) ? 'affinity_notes')
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'taste_bank_factors') <> 'array'
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'affinity_notes') <> 'array'
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'primary_score') <> 'object'
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'bandwidth') <> 'string'
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'intent') <> 'string'
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'selection_method') <> 'string'
        OR NOT ((e.recommendation_context::jsonb) -> 'primary_score' ? 'code')
        OR jsonb_typeof((e.recommendation_context::jsonb) -> 'primary_score' -> 'code') <> 'string'
        OR (((e.recommendation_context::jsonb) -> 'primary_score') ? 'value'
            AND jsonb_typeof(((e.recommendation_context::jsonb) -> 'primary_score') -> 'value') NOT IN ('number', 'null'))
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements((e.recommendation_context::jsonb) -> 'taste_bank_factors') AS f(value)
            WHERE jsonb_typeof(f.value) <> 'object'
               OR NOT (f.value ? 'code')
               OR jsonb_typeof(f.value -> 'code') <> 'string'
               OR ((f.value ? 'detail') AND jsonb_typeof(f.value -> 'detail') NOT IN ('string', 'null'))
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements((e.recommendation_context::jsonb) -> 'affinity_notes') AS n(value)
            WHERE jsonb_typeof(n.value) <> 'string'
        )
      );
    IF bad_live_count > 0 THEN
        RAISE EXCEPTION
            'recommendation_context backfill refused: % live events rows hold a non-null value that does not match the pinned shape; nothing was copied',
            bad_live_count;
    END IF;

    INSERT INTO public.event_recommendation_contexts (
        event_id, bandwidth, intent, selection_method, primary_score_code,
        primary_score_value
    )
    SELECT
        e.id,
        (e.recommendation_context::jsonb) ->> 'bandwidth',
        (e.recommendation_context::jsonb) ->> 'intent',
        (e.recommendation_context::jsonb) ->> 'selection_method',
        ((e.recommendation_context::jsonb) -> 'primary_score') ->> 'code',
        CASE
            WHEN jsonb_typeof((e.recommendation_context::jsonb) -> 'primary_score' -> 'value') = 'number'
                THEN ((e.recommendation_context::jsonb) -> 'primary_score' ->> 'value')::double precision
            ELSE NULL
        END
    FROM public.events e
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) = 'object'
    ON CONFLICT (event_id) DO NOTHING;
    GET DIAGNOSTICS copied_live = ROW_COUNT;

    INSERT INTO public.event_recommendation_context_taste_bank_factors (
        event_id, position, code, detail
    )
    SELECT
        e.id,
        (cand.ordinality - 1)::integer,
        (cand.value ->> 'code'),
        (cand.value ->> 'detail')
    FROM public.events e
    CROSS JOIN LATERAL jsonb_array_elements(
        e.recommendation_context::jsonb -> 'taste_bank_factors'
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) = 'object'
    ON CONFLICT (event_id, position) DO NOTHING;

    INSERT INTO public.event_recommendation_context_affinity_notes (
        event_id, position, note
    )
    SELECT
        e.id,
        (cand.ordinality - 1)::integer,
        cand.value #>> '{}'
    FROM public.events e
    CROSS JOIN LATERAL jsonb_array_elements(
        e.recommendation_context::jsonb -> 'affinity_notes'
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) = 'object'
      AND jsonb_typeof(cand.value) = 'string'
    ON CONFLICT (event_id, position) DO NOTHING;

    RAISE NOTICE 'recommendation_context backfill: copied % live event context rows', copied_live;

    -- Archive copy (reader_history_events_archive). Archived rows name deleted
    -- live rows, so candidate/factor ids stay plain columns; missing threads
    -- are not a concern here because recommendation context carries no thread
    -- references.
    SELECT count(*) INTO bad_archive_count
    FROM public.reader_history_events_archive a
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) <> 'null'
      AND (
        jsonb_typeof(a.recommendation_context::jsonb) <> 'object'
        OR NOT ((a.recommendation_context::jsonb) ? 'bandwidth')
        OR NOT ((a.recommendation_context::jsonb) ? 'intent')
        OR NOT ((a.recommendation_context::jsonb) ? 'selection_method')
        OR NOT ((a.recommendation_context::jsonb) ? 'taste_bank_factors')
        OR NOT ((a.recommendation_context::jsonb) ? 'primary_score')
        OR NOT ((a.recommendation_context::jsonb) ? 'affinity_notes')
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'taste_bank_factors') <> 'array'
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'affinity_notes') <> 'array'
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'primary_score') <> 'object'
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'bandwidth') <> 'string'
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'intent') <> 'string'
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'selection_method') <> 'string'
        OR NOT ((a.recommendation_context::jsonb) -> 'primary_score' ? 'code')
        OR jsonb_typeof((a.recommendation_context::jsonb) -> 'primary_score' -> 'code') <> 'string'
        OR (((a.recommendation_context::jsonb) -> 'primary_score') ? 'value'
            AND jsonb_typeof(((a.recommendation_context::jsonb) -> 'primary_score') -> 'value') NOT IN ('number', 'null'))
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements((a.recommendation_context::jsonb) -> 'taste_bank_factors') AS f(value)
            WHERE jsonb_typeof(f.value) <> 'object'
               OR NOT (f.value ? 'code')
               OR jsonb_typeof(f.value -> 'code') <> 'string'
               OR ((f.value ? 'detail') AND jsonb_typeof(f.value -> 'detail') NOT IN ('string', 'null'))
        )
        OR EXISTS (
            SELECT 1
            FROM jsonb_array_elements((a.recommendation_context::jsonb) -> 'affinity_notes') AS n(value)
            WHERE jsonb_typeof(n.value) <> 'string'
        )
      );
    IF bad_archive_count > 0 THEN
        RAISE EXCEPTION
            'recommendation_context backfill refused: % archive rows hold a non-null value that does not match the pinned shape; nothing was copied',
            bad_archive_count;
    END IF;

    INSERT INTO public.reader_history_event_recommendation_contexts (
        history_record_id, bandwidth, intent, selection_method, primary_score_code,
        primary_score_value
    )
    SELECT
        a.history_record_id,
        (a.recommendation_context::jsonb) ->> 'bandwidth',
        (a.recommendation_context::jsonb) ->> 'intent',
        (a.recommendation_context::jsonb) ->> 'selection_method',
        ((a.recommendation_context::jsonb) -> 'primary_score') ->> 'code',
        CASE
            WHEN jsonb_typeof((a.recommendation_context::jsonb) -> 'primary_score' -> 'value') = 'number'
                THEN ((a.recommendation_context::jsonb) -> 'primary_score' ->> 'value')::double precision
            ELSE NULL
        END
    FROM public.reader_history_events_archive a
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) = 'object'
    ON CONFLICT (history_record_id) DO NOTHING;
    GET DIAGNOSTICS copied_archive = ROW_COUNT;

    INSERT INTO public.reader_history_event_recommendation_context_taste_bank_factors (
        history_record_id, position, code, detail
    )
    SELECT
        a.history_record_id,
        (cand.ordinality - 1)::integer,
        (cand.value ->> 'code'),
        (cand.value ->> 'detail')
    FROM public.reader_history_events_archive a
    CROSS JOIN LATERAL jsonb_array_elements(
        a.recommendation_context::jsonb -> 'taste_bank_factors'
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) = 'object'
    ON CONFLICT (history_record_id, position) DO NOTHING;

    INSERT INTO public.reader_history_event_recommendation_context_affinity_notes (
        history_record_id, position, note
    )
    SELECT
        a.history_record_id,
        (cand.ordinality - 1)::integer,
        cand.value #>> '{}'
    FROM public.reader_history_events_archive a
    CROSS JOIN LATERAL jsonb_array_elements(
        a.recommendation_context::jsonb -> 'affinity_notes'
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) = 'object'
      AND jsonb_typeof(cand.value) = 'string'
    ON CONFLICT (history_record_id, position) DO NOTHING;

    RAISE NOTICE 'recommendation_context backfill: copied % archive event context rows', copied_archive;
END
$$;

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
            undo_of_issue_read_operation, session_id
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
            (p_row ->> 'session_id')::integer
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

        INSERT INTO public.reader_history_event_recommendation_contexts (
            history_record_id, bandwidth, intent, selection_method,
            primary_score_code, primary_score_value
        )
        SELECT
            p_history_id,
            (p_row -> 'recommendation_context') ->> 'bandwidth',
            (p_row -> 'recommendation_context') ->> 'intent',
            (p_row -> 'recommendation_context') ->> 'selection_method',
            ((p_row -> 'recommendation_context') -> 'primary_score') ->> 'code',
            CASE
                WHEN jsonb_typeof((p_row -> 'recommendation_context') -> 'primary_score' -> 'value') = 'number'
                    THEN ((p_row -> 'recommendation_context') -> 'primary_score' ->> 'value')::double precision
                ELSE NULL
            END
        WHERE p_row ? 'recommendation_context'
          AND jsonb_typeof(p_row -> 'recommendation_context') = 'object'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'bandwidth') = 'string'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'intent') = 'string'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'selection_method') = 'string'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'taste_bank_factors') = 'array'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'affinity_notes') = 'array'
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'primary_score') = 'object'
          AND (p_row -> 'recommendation_context' -> 'primary_score' ? 'code')
          AND jsonb_typeof(p_row -> 'recommendation_context' -> 'primary_score' -> 'code') = 'string'
          AND (NOT ((p_row -> 'recommendation_context' -> 'primary_score') ? 'value')
               OR jsonb_typeof((p_row -> 'recommendation_context' -> 'primary_score') -> 'value') IN ('number', 'null'))
          AND NOT EXISTS (
              SELECT 1
              FROM jsonb_array_elements(p_row -> 'recommendation_context' -> 'taste_bank_factors') AS f(value)
              WHERE jsonb_typeof(f.value) <> 'object'
                 OR NOT (f.value ? 'code')
                 OR jsonb_typeof(f.value -> 'code') <> 'string'
                 OR ((f.value ? 'detail') AND jsonb_typeof(f.value -> 'detail') NOT IN ('string', 'null'))
          )
          AND NOT EXISTS (
              SELECT 1
              FROM jsonb_array_elements(p_row -> 'recommendation_context' -> 'affinity_notes') AS n(value)
              WHERE jsonb_typeof(n.value) <> 'string'
          )
        ON CONFLICT (history_record_id) DO NOTHING;

        INSERT INTO public.reader_history_event_recommendation_context_taste_bank_factors (
            history_record_id, position, code, detail
        )
        SELECT
            p_history_id,
            (cand.ordinality - 1)::integer,
            (cand.value ->> 'code'),
            (cand.value ->> 'detail')
        FROM jsonb_array_elements(
            p_row -> 'recommendation_context' -> 'taste_bank_factors'
        ) WITH ORDINALITY AS cand(value, ordinality)
        WHERE EXISTS (
              SELECT 1
              FROM public.reader_history_event_recommendation_contexts c
              WHERE c.history_record_id = p_history_id
          )
        ON CONFLICT (history_record_id, position) DO NOTHING;

        INSERT INTO public.reader_history_event_recommendation_context_affinity_notes (
            history_record_id, position, note
        )
        SELECT
            p_history_id,
            (cand.ordinality - 1)::integer,
            cand.value #>> '{}'
        FROM jsonb_array_elements(
            p_row -> 'recommendation_context' -> 'affinity_notes'
        ) WITH ORDINALITY AS cand(value, ordinality)
        WHERE jsonb_typeof(cand.value) = 'string'
          AND EXISTS (
              SELECT 1
              FROM public.reader_history_event_recommendation_contexts c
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

-- archive_reader_history() is deliberately not replaced: the live journal
-- writer (with its FK link guard for mid-cascade deletes) already calls
-- reader_history_archive_typed() above, which now dual-writes the typed
-- rolling and recommendation contexts alongside the legacy JSON columns.

CREATE OR REPLACE FUNCTION public.reader_history_events_row_json(p_history_id bigint)
RETURNS jsonb
LANGUAGE plpgsql
STABLE
AS $$
DECLARE
    result jsonb;
    rec_ctx jsonb;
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

    SELECT CASE
        WHEN c.history_record_id IS NULL THEN NULL
        ELSE jsonb_build_object(
            'bandwidth', c.bandwidth,
            'intent', c.intent,
            'taste_bank_factors', COALESCE((
                SELECT jsonb_agg(jsonb_build_object('code', f.code, 'detail', f.detail) ORDER BY f.position)
                FROM public.reader_history_event_recommendation_context_taste_bank_factors f
                WHERE f.history_record_id = c.history_record_id
            ), '[]'::jsonb),
            'primary_score', jsonb_build_object('code', c.primary_score_code, 'value', c.primary_score_value),
            'affinity_notes', COALESCE((
                SELECT jsonb_agg(n.note ORDER BY n.position)
                FROM public.reader_history_event_recommendation_context_affinity_notes n
                WHERE n.history_record_id = c.history_record_id
            ), '[]'::jsonb),
            'selection_method', c.selection_method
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
        'recommendation_context', COALESCE(rec_ctx, e.recommendation_context::jsonb),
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
        'session_id', e.session_id
    )
    INTO result
    FROM public.reader_history_events_archive AS e
    WHERE e.history_record_id = p_history_id;
    RETURN result;
END;
$$;

-- Live read path (release 1): prefer typed storage, fall back to the legacy
-- JSON column so pre-trigger rows are still readable before backfill runs in
-- edge cases. Release 2 will drop the JSON fallback with the column.
CREATE OR REPLACE FUNCTION public.event_recommendation_context_json(p_event_id integer)
RETURNS jsonb
LANGUAGE sql
STABLE
AS $$
    SELECT CASE
        WHEN c.event_id IS NULL THEN (
            SELECT CASE
                WHEN e.recommendation_context IS NULL THEN NULL
                ELSE e.recommendation_context::jsonb
            END
            FROM public.events e
            WHERE e.id = p_event_id
        )
        ELSE jsonb_build_object(
            'bandwidth', c.bandwidth,
            'intent', c.intent,
            'taste_bank_factors', COALESCE((
                SELECT jsonb_agg(jsonb_build_object('code', f.code, 'detail', f.detail) ORDER BY f.position)
                FROM public.event_recommendation_context_taste_bank_factors f
                WHERE f.event_id = c.event_id
            ), '[]'::jsonb),
            'primary_score', jsonb_build_object('code', c.primary_score_code, 'value', c.primary_score_value),
            'affinity_notes', COALESCE((
                SELECT jsonb_agg(n.note ORDER BY n.position)
                FROM public.event_recommendation_context_affinity_notes n
                WHERE n.event_id = c.event_id
            ), '[]'::jsonb),
            'selection_method', c.selection_method
        )
    END
    FROM (SELECT p_event_id AS event_id_lookup) q
    LEFT JOIN public.event_recommendation_contexts c ON c.event_id = q.event_id_lookup;
$$;

-- Live write path (release 1): dual-write typed rows whenever the legacy JSON
-- column is written. This keeps post-migration live rows in sync so the
-- "every stored context has a typed copy" invariant holds before release 2.
CREATE OR REPLACE FUNCTION public.sync_event_recommendation_context()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    ctx jsonb;
BEGIN
    IF NEW.recommendation_context IS NULL THEN
        DELETE FROM public.event_recommendation_contexts WHERE event_id = NEW.id;
        RETURN NEW;
    END IF;

    ctx := NEW.recommendation_context::jsonb;
    IF jsonb_typeof(ctx) = 'null' THEN
        DELETE FROM public.event_recommendation_contexts WHERE event_id = NEW.id;
        RETURN NEW;
    END IF;

    IF jsonb_typeof(ctx) <> 'object'
       OR NOT (ctx ? 'bandwidth')
       OR NOT (ctx ? 'intent')
       OR NOT (ctx ? 'selection_method')
       OR NOT (ctx ? 'taste_bank_factors')
       OR NOT (ctx ? 'primary_score')
       OR NOT (ctx ? 'affinity_notes')
       OR jsonb_typeof(ctx -> 'bandwidth') <> 'string'
       OR jsonb_typeof(ctx -> 'intent') <> 'string'
       OR jsonb_typeof(ctx -> 'selection_method') <> 'string'
       OR jsonb_typeof(ctx -> 'taste_bank_factors') <> 'array'
       OR jsonb_typeof(ctx -> 'affinity_notes') <> 'array'
       OR jsonb_typeof(ctx -> 'primary_score') <> 'object'
       OR NOT ((ctx -> 'primary_score') ? 'code')
       OR jsonb_typeof((ctx -> 'primary_score') -> 'code') <> 'string'
       OR (((ctx -> 'primary_score') ? 'value')
           AND jsonb_typeof((ctx -> 'primary_score') -> 'value') NOT IN ('number', 'null'))
       OR EXISTS (
           SELECT 1 FROM jsonb_array_elements(ctx -> 'taste_bank_factors') AS f(value)
           WHERE jsonb_typeof(f.value) <> 'object'
              OR NOT (f.value ? 'code')
              OR jsonb_typeof(f.value -> 'code') <> 'string'
              OR ((f.value ? 'detail') AND jsonb_typeof(f.value -> 'detail') NOT IN ('string', 'null'))
       )
       OR EXISTS (
           SELECT 1 FROM jsonb_array_elements(ctx -> 'affinity_notes') AS n(value)
           WHERE jsonb_typeof(n.value) <> 'string'
       )
    THEN
        RAISE EXCEPTION
            'recommendation_context write refused: event % has a non-null value that does not match the pinned shape',
            NEW.id;
    END IF;

    INSERT INTO public.event_recommendation_contexts (
        event_id, bandwidth, intent, selection_method, primary_score_code, primary_score_value
    ) VALUES (
        NEW.id,
        ctx ->> 'bandwidth',
        ctx ->> 'intent',
        ctx ->> 'selection_method',
        (ctx -> 'primary_score') ->> 'code',
        CASE
            WHEN jsonb_typeof((ctx -> 'primary_score') -> 'value') = 'number'
                THEN ((ctx -> 'primary_score') ->> 'value')::double precision
            ELSE NULL
        END
    )
    ON CONFLICT (event_id) DO UPDATE SET
        bandwidth = EXCLUDED.bandwidth,
        intent = EXCLUDED.intent,
        selection_method = EXCLUDED.selection_method,
        primary_score_code = EXCLUDED.primary_score_code,
        primary_score_value = EXCLUDED.primary_score_value;

    DELETE FROM public.event_recommendation_context_taste_bank_factors WHERE event_id = NEW.id;
    INSERT INTO public.event_recommendation_context_taste_bank_factors (event_id, position, code, detail)
    SELECT
        NEW.id,
        (cand.ordinality - 1)::integer,
        cand.value ->> 'code',
        cand.value ->> 'detail'
    FROM jsonb_array_elements(ctx -> 'taste_bank_factors') WITH ORDINALITY AS cand(value, ordinality);

    DELETE FROM public.event_recommendation_context_affinity_notes WHERE event_id = NEW.id;
    INSERT INTO public.event_recommendation_context_affinity_notes (event_id, position, note)
    SELECT
        NEW.id,
        (cand.ordinality - 1)::integer,
        cand.value #>> '{}'
    FROM jsonb_array_elements(ctx -> 'affinity_notes') WITH ORDINALITY AS cand(value, ordinality)
    WHERE jsonb_typeof(cand.value) = 'string';

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS sync_event_recommendation_context_trigger ON public.events;
CREATE TRIGGER sync_event_recommendation_context_trigger
AFTER INSERT OR UPDATE OF recommendation_context ON public.events
FOR EACH ROW
EXECUTE FUNCTION public.sync_event_recommendation_context();
