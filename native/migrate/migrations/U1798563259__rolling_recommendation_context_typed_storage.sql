-- #8273 release 1 of 2: typed storage for rolling recommendation context.
--
-- Additive only (owner rule 2026-12-20): create typed tables, copy every stored
-- JSON value into them, and dual-write / dual-read them from the archive
-- functions. The JSON columns stay as the rollback copy until release 2 drops
-- them. No existing row is updated or deleted.
--
-- Source shape (retired Python app, roll_service._build_rolling_recommendation_context):
--   schema_version: int
--   algorithm_version: text
--   control_mode: text
--   die_size: int
--   selected_queue_position: int
--   bounded_candidate_ids: list[int] (thread ids, queue-position order)
--   selected_index: int
--   selection_method: text
--   session_timezone: text | null
--   local_hour: int | null
--   selected_thread_last_rating: float | null
--   selected_thread_last_activity_at: ISO-8601 timestamptz string | null
--   effort_estimate: text | null
--
-- Retention: both live tables cascade from events -> context -> candidates, so
-- no separate purge path is needed. Archive tables cascade from
-- reader_history_records.
--
-- Archive id rule (V24): archived candidate thread ids name deleted live rows
-- and stay plain columns with a legacy marker, not foreign keys.

CREATE TABLE IF NOT EXISTS public.event_rolling_recommendation_contexts (
    event_id integer PRIMARY KEY
        REFERENCES public.events(id) ON DELETE CASCADE,
    schema_version integer NOT NULL,
    algorithm_version text NOT NULL,
    control_mode text NOT NULL,
    die_size integer NOT NULL,
    selected_queue_position integer NOT NULL,
    selected_index integer NOT NULL,
    selection_method text NOT NULL,
    session_timezone text,
    local_hour integer,
    selected_thread_last_rating double precision,
    selected_thread_last_activity_at timestamp with time zone,
    effort_estimate text
);

CREATE TABLE IF NOT EXISTS public.event_rolling_recommendation_context_candidates (
    event_id integer NOT NULL,
    position integer NOT NULL,
    candidate_thread_id integer NOT NULL,
    CONSTRAINT event_rolling_rec_ctx_candidates_pkey
        PRIMARY KEY (event_id, position),
    CONSTRAINT event_rolling_rec_ctx_candidates_event_id_fkey
        FOREIGN KEY (event_id)
        REFERENCES public.event_rolling_recommendation_contexts(event_id)
        ON DELETE CASCADE,
    CONSTRAINT event_rolling_rec_ctx_candidates_thread_id_fkey
        FOREIGN KEY (candidate_thread_id)
        REFERENCES public.threads(id)
        ON DELETE CASCADE
);

-- R3 (#7590): every FK has a leading-column index. The primary key already
-- leads the event_id reference; candidate_thread_id needs its own.
CREATE INDEX IF NOT EXISTS ix_event_rolling_rec_ctx_candidates_thread_id
    ON public.event_rolling_recommendation_context_candidates
    USING btree (candidate_thread_id);

CREATE TABLE IF NOT EXISTS public.reader_history_event_rolling_recommendation_contexts (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records(id) ON DELETE CASCADE,
    schema_version integer NOT NULL,
    algorithm_version text NOT NULL,
    control_mode text NOT NULL,
    die_size integer NOT NULL,
    selected_queue_position integer NOT NULL,
    selected_index integer NOT NULL,
    selection_method text NOT NULL,
    session_timezone text,
    local_hour integer,
    selected_thread_last_rating double precision,
    selected_thread_last_activity_at timestamp with time zone,
    effort_estimate text
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_rolling_recommendation_context_candidates (
    history_record_id bigint NOT NULL,
    position integer NOT NULL,
    candidate_thread_id integer NOT NULL,
    CONSTRAINT reader_history_event_rolling_rec_ctx_candidates_pkey
        PRIMARY KEY (history_record_id, position),
    CONSTRAINT reader_history_event_rolling_rec_ctx_candidates_record_fkey
        FOREIGN KEY (history_record_id)
        REFERENCES public.reader_history_event_rolling_recommendation_contexts(history_record_id)
        ON DELETE CASCADE
);

COMMENT ON COLUMN public.reader_history_event_rolling_recommendation_context_candidates.candidate_thread_id
    IS 'legacy: #7598';

DO $$
DECLARE
    bad_live_count bigint;
    bad_archive_count bigint;
    orphan_live_candidate_count bigint;
    copied_live bigint := 0;
    copied_archive bigint := 0;
BEGIN
    -- Refuse to silently drop any live JSON value that does not match the
    -- pinned shape. SQL NULL and the JSON value null both mean "no context".
    SELECT count(*) INTO bad_live_count
    FROM public.events e
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) <> 'null'
      AND (
        jsonb_typeof(e.rolling_recommendation_context::jsonb) <> 'object'
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'schema_version')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'algorithm_version')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'control_mode')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'die_size')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'selected_queue_position')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'selected_index')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'selection_method')
        OR NOT ((e.rolling_recommendation_context::jsonb) ? 'bounded_candidate_ids')
        OR jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') NOT IN ('array', 'null')
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'schema_version') NOT IN ('number'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'algorithm_version') NOT IN ('string'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'control_mode') NOT IN ('string'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'die_size') NOT IN ('number'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_queue_position') NOT IN ('number'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_index') NOT IN ('number'))
        OR (jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selection_method') NOT IN ('string'))
      );
    IF bad_live_count > 0 THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: % live events rows hold a non-null value that does not match the pinned shape; nothing was copied',
            bad_live_count;
    END IF;

    -- Refuse if any candidate id would be lost because the referenced thread
    -- no longer exists. The live typed table enforces the FK to threads.
    SELECT count(*) INTO orphan_live_candidate_count
    FROM public.events e
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE
            WHEN jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') = 'array'
                THEN (e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids'
            ELSE '[]'::jsonb
        END
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object'
      AND jsonb_typeof(cand.value) = 'number'
      AND NOT EXISTS (
          SELECT 1 FROM public.threads t WHERE t.id = (cand.value #>> '{}')::integer
      );
    IF orphan_live_candidate_count > 0 THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: % live candidate id(s) reference missing threads and cannot be preserved by the typed FK; nothing was copied',
            orphan_live_candidate_count;
    END IF;

    -- Refuse non-integer candidate elements (would be silently mangled).
    IF EXISTS (
        SELECT 1
        FROM public.events e
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') = 'array'
                    THEN (e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids'
                ELSE '[]'::jsonb
            END
        ) AS cand(value)
        WHERE e.rolling_recommendation_context IS NOT NULL
          AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object'
          AND jsonb_typeof(cand.value) <> 'number'
    ) THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: a live candidate id is not a number; nothing was copied';
    END IF;

    INSERT INTO public.event_rolling_recommendation_contexts (
        event_id, schema_version, algorithm_version, control_mode, die_size,
        selected_queue_position, selected_index, selection_method,
        session_timezone, local_hour, selected_thread_last_rating,
        selected_thread_last_activity_at, effort_estimate
    )
    SELECT
        e.id,
        ((e.rolling_recommendation_context::jsonb) ->> 'schema_version')::integer,
        (e.rolling_recommendation_context::jsonb) ->> 'algorithm_version',
        (e.rolling_recommendation_context::jsonb) ->> 'control_mode',
        ((e.rolling_recommendation_context::jsonb) ->> 'die_size')::integer,
        ((e.rolling_recommendation_context::jsonb) ->> 'selected_queue_position')::integer,
        ((e.rolling_recommendation_context::jsonb) ->> 'selected_index')::integer,
        (e.rolling_recommendation_context::jsonb) ->> 'selection_method',
        NULLIF((e.rolling_recommendation_context::jsonb) ->> 'session_timezone', ''),
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'local_hour'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'local_hour') = 'number'
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'selected_thread_last_rating'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_thread_last_rating') = 'number'
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'selected_thread_last_activity_at'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'selected_thread_last_activity_at') = 'string'
                 AND ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at') <> ''
                THEN ((e.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN (e.rolling_recommendation_context::jsonb) ? 'effort_estimate'
                 AND jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'effort_estimate') = 'string'
                THEN (e.rolling_recommendation_context::jsonb) ->> 'effort_estimate'
            ELSE NULL
        END
    FROM public.events e
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object'
    ON CONFLICT (event_id) DO NOTHING;
    GET DIAGNOSTICS copied_live = ROW_COUNT;

    INSERT INTO public.event_rolling_recommendation_context_candidates (
        event_id, position, candidate_thread_id
    )
    SELECT
        e.id,
        (cand.ordinality - 1)::integer,
        (cand.value #>> '{}')::integer
    FROM public.events e
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE
            WHEN jsonb_typeof((e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') = 'array'
                THEN (e.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids'
            ELSE '[]'::jsonb
        END
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE e.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'object'
    ON CONFLICT (event_id, position) DO NOTHING;

    RAISE NOTICE 'rolling_recommendation_context backfill: copied % live event context rows', copied_live;

    -- Archive copy (reader_history_events_archive). The archive keeps dead
    -- thread ids as plain columns (V24 rule), so missing threads are preserved.
    SELECT count(*) INTO bad_archive_count
    FROM public.reader_history_events_archive a
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(a.rolling_recommendation_context::jsonb) <> 'null'
      AND (
        jsonb_typeof(a.rolling_recommendation_context::jsonb) <> 'object'
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'schema_version')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'algorithm_version')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'control_mode')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'die_size')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'selected_queue_position')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'selected_index')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'selection_method')
        OR NOT ((a.rolling_recommendation_context::jsonb) ? 'bounded_candidate_ids')
        OR jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') NOT IN ('array', 'null')
      );
    IF bad_archive_count > 0 THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: % archive rows hold a non-null value that does not match the pinned shape; nothing was copied',
            bad_archive_count;
    END IF;

    IF EXISTS (
        SELECT 1
        FROM public.reader_history_events_archive a
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') = 'array'
                    THEN (a.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids'
                ELSE '[]'::jsonb
            END
        ) AS cand(value)
        WHERE a.rolling_recommendation_context IS NOT NULL
          AND jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'object'
          AND jsonb_typeof(cand.value) <> 'number'
    ) THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: an archive candidate id is not a number; nothing was copied';
    END IF;

    INSERT INTO public.reader_history_event_rolling_recommendation_contexts (
        history_record_id, schema_version, algorithm_version, control_mode,
        die_size, selected_queue_position, selected_index, selection_method,
        session_timezone, local_hour, selected_thread_last_rating,
        selected_thread_last_activity_at, effort_estimate
    )
    SELECT
        a.history_record_id,
        ((a.rolling_recommendation_context::jsonb) ->> 'schema_version')::integer,
        (a.rolling_recommendation_context::jsonb) ->> 'algorithm_version',
        (a.rolling_recommendation_context::jsonb) ->> 'control_mode',
        ((a.rolling_recommendation_context::jsonb) ->> 'die_size')::integer,
        ((a.rolling_recommendation_context::jsonb) ->> 'selected_queue_position')::integer,
        ((a.rolling_recommendation_context::jsonb) ->> 'selected_index')::integer,
        (a.rolling_recommendation_context::jsonb) ->> 'selection_method',
        NULLIF((a.rolling_recommendation_context::jsonb) ->> 'session_timezone', ''),
        CASE
            WHEN (a.rolling_recommendation_context::jsonb) ? 'local_hour'
                 AND jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'local_hour') = 'number'
                THEN ((a.rolling_recommendation_context::jsonb) ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN (a.rolling_recommendation_context::jsonb) ? 'selected_thread_last_rating'
                 AND jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'selected_thread_last_rating') = 'number'
                THEN ((a.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN (a.rolling_recommendation_context::jsonb) ? 'selected_thread_last_activity_at'
                 AND jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'selected_thread_last_activity_at') = 'string'
                 AND ((a.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at') <> ''
                THEN ((a.rolling_recommendation_context::jsonb) ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN (a.rolling_recommendation_context::jsonb) ? 'effort_estimate'
                 AND jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'effort_estimate') = 'string'
                THEN (a.rolling_recommendation_context::jsonb) ->> 'effort_estimate'
            ELSE NULL
        END
    FROM public.reader_history_events_archive a
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'object'
    ON CONFLICT (history_record_id) DO NOTHING;
    GET DIAGNOSTICS copied_archive = ROW_COUNT;

    INSERT INTO public.reader_history_event_rolling_recommendation_context_candidates (
        history_record_id, position, candidate_thread_id
    )
    SELECT
        a.history_record_id,
        (cand.ordinality - 1)::integer,
        (cand.value #>> '{}')::integer
    FROM public.reader_history_events_archive a
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE
            WHEN jsonb_typeof((a.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids') = 'array'
                THEN (a.rolling_recommendation_context::jsonb) -> 'bounded_candidate_ids'
            ELSE '[]'::jsonb
        END
    ) WITH ORDINALITY AS cand(value, ordinality)
    WHERE a.rolling_recommendation_context IS NOT NULL
      AND jsonb_typeof(a.rolling_recommendation_context::jsonb) = 'object'
    ON CONFLICT (history_record_id, position) DO NOTHING;

    RAISE NOTICE 'rolling_recommendation_context backfill: copied % archive event context rows', copied_archive;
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
        WHERE p_row ? 'rolling_recommendation_context'
          AND jsonb_typeof(p_row -> 'rolling_recommendation_context') = 'object'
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

-- Keep the V24 journal writer, and dual-write the typed row in the same
-- trigger call.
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

    INSERT INTO public.reader_history_records (
        source_table, source_id, operation, reason, user_id, thread_id,
        issue_id, issue_number, event_type, rating, occurred_at, row_data
    ) VALUES (
        TG_TABLE_NAME, (old_data ->> 'id')::bigint, v_operation, v_reason,
        v_user_id, v_thread_id, v_issue_id, v_issue_number, v_event_type,
        v_rating, v_occurred_at, old_data
    ) RETURNING id INTO v_history_id;

    PERFORM public.reader_history_archive_typed(
        v_history_id, TG_TABLE_NAME, v_reason, now(), old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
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
        'session_id', e.session_id
    )
    INTO result
    FROM public.reader_history_events_archive AS e
    WHERE e.history_record_id = p_history_id;
    RETURN result;
END;
$$;

