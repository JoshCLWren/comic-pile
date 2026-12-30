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
-- Rows written before 2026-09-18 have no control_mode key: the writer then
-- hardcoded algorithm_version 'legacy' and the control-mode vocabulary did
-- not exist yet. Those rows are accepted and their typed control_mode is
-- derived from algorithm_version ('legacy' -> 'legacy', otherwise
-- 'contextual'), matching the retired recommendation_version mapping.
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
    -- Normalize once per row: some historical writers stored the JSON object
    -- as a JSON string value (double-encoded). Accept that form only when the
    -- inner text parses as a JSON object; every other non-object stays invalid
    -- and is refused below so no value is silently dropped.
    -- Refuse to silently drop any live JSON value that does not match the
    -- pinned shape. SQL NULL and the JSON value null both mean "no context".
    SELECT count(*) INTO bad_live_count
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
      AND jsonb_typeof(n.ctx) <> 'null'
      AND (
        jsonb_typeof(n.ctx) <> 'object'
        OR NOT (n.ctx ? 'schema_version')
        OR NOT (n.ctx ? 'algorithm_version')
        OR NOT (n.ctx ? 'die_size')
        OR NOT (n.ctx ? 'selected_queue_position')
        OR NOT (n.ctx ? 'selected_index')
        OR NOT (n.ctx ? 'selection_method')
        OR NOT (n.ctx ? 'bounded_candidate_ids')
        OR jsonb_typeof(n.ctx -> 'bounded_candidate_ids') NOT IN ('array', 'null')
        OR (jsonb_typeof(n.ctx -> 'schema_version') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'algorithm_version') NOT IN ('string'))
        OR ((n.ctx ? 'control_mode')
            AND jsonb_typeof(n.ctx -> 'control_mode') NOT IN ('string', 'null'))
        OR (jsonb_typeof(n.ctx -> 'die_size') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selected_queue_position') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selected_index') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selection_method') NOT IN ('string'))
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
        ) AS cand(value)
        WHERE e.rolling_recommendation_context IS NOT NULL
          AND jsonb_typeof(n.ctx) = 'object'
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
            WHEN (n.ctx ? 'local_hour')
                 AND jsonb_typeof(n.ctx -> 'local_hour') = 'number'
                THEN (n.ctx ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'selected_thread_last_rating')
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_rating') = 'number'
                THEN (n.ctx ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'selected_thread_last_activity_at')
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_activity_at') = 'string'
                 AND (n.ctx ->> 'selected_thread_last_activity_at') <> ''
                THEN (n.ctx ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'effort_estimate')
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
    GET DIAGNOSTICS copied_live = ROW_COUNT;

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
    ON CONFLICT (event_id, position) DO NOTHING;

    RAISE NOTICE 'rolling_recommendation_context backfill: copied % live event context rows', copied_live;

    -- Archive copy (reader_history_events_archive). The archive keeps dead
    -- thread ids as plain columns (V24 rule), so missing threads are preserved.
    SELECT count(*) INTO bad_archive_count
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
      AND jsonb_typeof(n.ctx) <> 'null'
      AND (
        jsonb_typeof(n.ctx) <> 'object'
        OR NOT (n.ctx ? 'schema_version')
        OR NOT (n.ctx ? 'algorithm_version')
        OR NOT (n.ctx ? 'die_size')
        OR NOT (n.ctx ? 'selected_queue_position')
        OR NOT (n.ctx ? 'selected_index')
        OR NOT (n.ctx ? 'selection_method')
        OR NOT (n.ctx ? 'bounded_candidate_ids')
        OR jsonb_typeof(n.ctx -> 'bounded_candidate_ids') NOT IN ('array', 'null')
        OR (jsonb_typeof(n.ctx -> 'schema_version') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'algorithm_version') NOT IN ('string'))
        OR ((n.ctx ? 'control_mode')
            AND jsonb_typeof(n.ctx -> 'control_mode') NOT IN ('string', 'null'))
        OR (jsonb_typeof(n.ctx -> 'die_size') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selected_queue_position') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selected_index') NOT IN ('number'))
        OR (jsonb_typeof(n.ctx -> 'selection_method') NOT IN ('string'))
      );
    IF bad_archive_count > 0 THEN
        RAISE EXCEPTION
            'rolling_recommendation_context backfill refused: % archive rows hold a non-null value that does not match the pinned shape; nothing was copied',
            bad_archive_count;
    END IF;

    IF EXISTS (
        SELECT 1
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
        ) AS cand(value)
        WHERE a.rolling_recommendation_context IS NOT NULL
          AND jsonb_typeof(n.ctx) = 'object'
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
            WHEN (n.ctx ? 'local_hour')
                 AND jsonb_typeof(n.ctx -> 'local_hour') = 'number'
                THEN (n.ctx ->> 'local_hour')::integer
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'selected_thread_last_rating')
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_rating') = 'number'
                THEN (n.ctx ->> 'selected_thread_last_rating')::double precision
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'selected_thread_last_activity_at')
                 AND jsonb_typeof(n.ctx -> 'selected_thread_last_activity_at') = 'string'
                 AND (n.ctx ->> 'selected_thread_last_activity_at') <> ''
                THEN (n.ctx ->> 'selected_thread_last_activity_at')::timestamptz
            ELSE NULL
        END,
        CASE
            WHEN (n.ctx ? 'effort_estimate')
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
    GET DIAGNOSTICS copied_archive = ROW_COUNT;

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
-- rolling recommendation context alongside the legacy JSON column.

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

