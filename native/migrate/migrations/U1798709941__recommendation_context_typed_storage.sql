-- #8272 release 1 of 2: typed storage for events.recommendation_context.
--
-- Additive only: create typed tables, copy every stored JSON value into
-- them, and dual-write / dual-read them from the archive functions. The
-- JSON columns stay as the rollback copy until release 2 drops them.
--
-- Pinned source shape (build_recommendation_context in reading_effort.py):
--   v2: {context_version, selected_candidate, candidate_weights,
--        selected_weight, bandwidth, bandwidth_source, bandwidth_confidence,
--        random_bypass, balanced_neutrality, algorithm_version, control_mode}
--   v1: {context_version, selected_candidate} only.
-- selected_candidate keys: thread_id, issue_id, issue_number, effort_minutes,
--   effort_band, effort_source, effort_confidence, effort_sample_count.
-- candidate_weights entries: candidate_id, weight, reasons, factors.
--
-- Unknown keys/values are refused so no data is silently discarded.

CREATE TABLE IF NOT EXISTS public.event_recommendation_contexts (
    event_id integer PRIMARY KEY REFERENCES public.events(id) ON DELETE CASCADE,
    context_version integer NOT NULL,
    sc_thread_id integer NOT NULL,
    sc_issue_id integer,
    sc_has_issue_number boolean NOT NULL DEFAULT false,
    sc_issue_number text,
    sc_has_effort_minutes boolean NOT NULL DEFAULT false,
    sc_effort_minutes double precision,
    sc_has_effort_band boolean NOT NULL DEFAULT false,
    sc_effort_band text,
    sc_has_effort_source boolean NOT NULL DEFAULT false,
    sc_effort_source text,
    sc_has_effort_confidence boolean NOT NULL DEFAULT false,
    sc_effort_confidence double precision,
    sc_has_effort_sample_count boolean NOT NULL DEFAULT false,
    sc_effort_sample_count integer,
    has_candidate_weights boolean NOT NULL DEFAULT false,
    candidate_weights_is_null boolean NOT NULL DEFAULT true,
    has_selected_weight boolean NOT NULL DEFAULT false,
    selected_weight double precision,
    has_bandwidth boolean NOT NULL DEFAULT false,
    bandwidth text,
    has_bandwidth_source boolean NOT NULL DEFAULT false,
    bandwidth_source text,
    has_bandwidth_confidence boolean NOT NULL DEFAULT false,
    bandwidth_confidence double precision,
    has_random_bypass boolean NOT NULL DEFAULT false,
    random_bypass boolean,
    has_balanced_neutrality boolean NOT NULL DEFAULT false,
    balanced_neutrality boolean,
    has_algorithm_version boolean NOT NULL DEFAULT false,
    algorithm_version text,
    has_control_mode boolean NOT NULL DEFAULT false,
    control_mode text
);

CREATE TABLE IF NOT EXISTS public.event_recommendation_context_candidate_weights (
    event_id integer NOT NULL,
    position integer NOT NULL,
    candidate_id integer NOT NULL,
    weight double precision NOT NULL,
    reasons text[] NOT NULL,
    factors text[] NOT NULL,
    CONSTRAINT event_rec_ctx_candidate_weights_pkey PRIMARY KEY (event_id, position),
    CONSTRAINT event_rec_ctx_candidate_weights_event_fkey
        FOREIGN KEY (event_id) REFERENCES public.event_recommendation_contexts(event_id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_event_rec_ctx_candidate_weights_event
    ON public.event_recommendation_context_candidate_weights USING btree (event_id);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_contexts (
    history_record_id bigint PRIMARY KEY REFERENCES public.reader_history_records(id) ON DELETE CASCADE,
    context_version integer NOT NULL,
    sc_thread_id integer NOT NULL,
    sc_issue_id integer,
    sc_has_issue_number boolean NOT NULL DEFAULT false,
    sc_issue_number text,
    sc_has_effort_minutes boolean NOT NULL DEFAULT false,
    sc_effort_minutes double precision,
    sc_has_effort_band boolean NOT NULL DEFAULT false,
    sc_effort_band text,
    sc_has_effort_source boolean NOT NULL DEFAULT false,
    sc_effort_source text,
    sc_has_effort_confidence boolean NOT NULL DEFAULT false,
    sc_effort_confidence double precision,
    sc_has_effort_sample_count boolean NOT NULL DEFAULT false,
    sc_effort_sample_count integer,
    has_candidate_weights boolean NOT NULL DEFAULT false,
    candidate_weights_is_null boolean NOT NULL DEFAULT true,
    has_selected_weight boolean NOT NULL DEFAULT false,
    selected_weight double precision,
    has_bandwidth boolean NOT NULL DEFAULT false,
    bandwidth text,
    has_bandwidth_source boolean NOT NULL DEFAULT false,
    bandwidth_source text,
    has_bandwidth_confidence boolean NOT NULL DEFAULT false,
    bandwidth_confidence double precision,
    has_random_bypass boolean NOT NULL DEFAULT false,
    random_bypass boolean,
    has_balanced_neutrality boolean NOT NULL DEFAULT false,
    balanced_neutrality boolean,
    has_algorithm_version boolean NOT NULL DEFAULT false,
    algorithm_version text,
    has_control_mode boolean NOT NULL DEFAULT false,
    control_mode text
);

CREATE TABLE IF NOT EXISTS public.reader_history_event_recommendation_context_candidate_weights (
    history_record_id bigint NOT NULL,
    position integer NOT NULL,
    candidate_id integer NOT NULL,
    weight double precision NOT NULL,
    reasons text[] NOT NULL,
    factors text[] NOT NULL,
    CONSTRAINT reader_history_event_rec_ctx_cw_pkey PRIMARY KEY (history_record_id, position),
    CONSTRAINT reader_history_event_rec_ctx_cw_record_fkey
        FOREIGN KEY (history_record_id) REFERENCES public.reader_history_event_recommendation_contexts(history_record_id)
        ON DELETE CASCADE
);

DO $$
DECLARE
    bad_live bigint;
    bad_archive bigint;
    copied_live bigint := 0;
    copied_archive bigint := 0;
BEGIN
    -- Live events: refuse any non-null, non-json-null value that doesn't match
    -- the pinned shape (no silent discard / no defaulting).
    WITH normalized AS (
        SELECT e.id,
            CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
    ), bad AS (
        SELECT n.id
        FROM normalized n
        WHERE jsonb_typeof(n.ctx) <> 'null'
          AND (
            jsonb_typeof(n.ctx) <> 'object'
            OR NOT (n.ctx ? 'context_version')
            OR jsonb_typeof(n.ctx -> 'context_version') <> 'number'
            OR NOT (n.ctx ? 'selected_candidate')
            OR jsonb_typeof(n.ctx -> 'selected_candidate') <> 'object'
            -- top-level unknown keys
            OR EXISTS (
                SELECT 1 FROM jsonb_object_keys(n.ctx) AS k(key)
                WHERE k.key NOT IN (
                    'context_version','selected_candidate','candidate_weights','selected_weight',
                    'bandwidth','bandwidth_source','bandwidth_confidence','random_bypass',
                    'balanced_neutrality','algorithm_version','control_mode'
                )
            )
            -- selected_candidate unknown keys / bad types
            OR EXISTS (
                SELECT 1 FROM jsonb_object_keys(n.ctx -> 'selected_candidate') AS k(key)
                WHERE k.key NOT IN (
                    'thread_id','issue_id','issue_number','effort_minutes','effort_band',
                    'effort_source','effort_confidence','effort_sample_count'
                )
            )
            OR NOT ((n.ctx -> 'selected_candidate') ? 'thread_id')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'thread_id') <> 'number'
            OR ((n.ctx -> 'selected_candidate') ? 'issue_id' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'issue_number' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_number') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_minutes' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_band' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_source' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_confidence' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_sample_count' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') NOT IN ('number','null'))
            -- v2 field type checks when present
            OR ((n.ctx ? 'candidate_weights') AND jsonb_typeof(n.ctx -> 'candidate_weights') NOT IN ('array','null'))
            OR ((n.ctx ? 'selected_weight') AND jsonb_typeof(n.ctx -> 'selected_weight') NOT IN ('number','null'))
            OR ((n.ctx ? 'bandwidth') AND jsonb_typeof(n.ctx -> 'bandwidth') NOT IN ('string','null'))
            OR ((n.ctx ? 'bandwidth_source') AND jsonb_typeof(n.ctx -> 'bandwidth_source') NOT IN ('string','null'))
            OR ((n.ctx ? 'bandwidth_confidence') AND jsonb_typeof(n.ctx -> 'bandwidth_confidence') NOT IN ('number','null'))
            OR ((n.ctx ? 'random_bypass') AND jsonb_typeof(n.ctx -> 'random_bypass') NOT IN ('boolean','null'))
            OR ((n.ctx ? 'balanced_neutrality') AND jsonb_typeof(n.ctx -> 'balanced_neutrality') NOT IN ('boolean','null'))
            OR ((n.ctx ? 'algorithm_version') AND jsonb_typeof(n.ctx -> 'algorithm_version') NOT IN ('string','null'))
            OR ((n.ctx ? 'control_mode') AND jsonb_typeof(n.ctx -> 'control_mode') NOT IN ('string','null'))
            -- candidate_weights element validation
            OR EXISTS (
                SELECT 1
                FROM jsonb_array_elements(
                    CASE WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array' THEN n.ctx -> 'candidate_weights' ELSE '[]'::jsonb END
                ) AS cw(value)
                WHERE jsonb_typeof(cw.value) <> 'object'
                   OR EXISTS (
                       SELECT 1 FROM jsonb_object_keys(cw.value) AS ck(key)
                       WHERE ck.key NOT IN ('candidate_id','weight','reasons','factors')
                   )
                   OR NOT (cw.value ? 'candidate_id') OR jsonb_typeof(cw.value -> 'candidate_id') <> 'number'
                   OR NOT (cw.value ? 'weight') OR jsonb_typeof(cw.value -> 'weight') <> 'number'
                   OR NOT (cw.value ? 'reasons') OR jsonb_typeof(cw.value -> 'reasons') <> 'array'
                   OR NOT (cw.value ? 'factors') OR jsonb_typeof(cw.value -> 'factors') <> 'array'
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(cw.value -> 'reasons') r(v) WHERE jsonb_typeof(r.v) <> 'string')
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(cw.value -> 'factors') f(v) WHERE jsonb_typeof(f.v) <> 'string')
            )
          )
    )
    SELECT count(*) INTO bad_live FROM bad;
    IF bad_live > 0 THEN
        RAISE EXCEPTION 'recommendation_context backfill refused: % live events rows hold a non-null value that does not match the pinned shape; nothing was copied', bad_live;
    END IF;

    -- Archive rows
    WITH normalized AS (
        SELECT a.history_record_id,
            CASE
                WHEN jsonb_typeof(a.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((a.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((a.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE a.recommendation_context::jsonb
            END AS ctx
        FROM public.reader_history_events_archive a
        WHERE a.recommendation_context IS NOT NULL
    ), bad AS (
        SELECT n.history_record_id
        FROM normalized n
        WHERE jsonb_typeof(n.ctx) <> 'null'
          AND (
            jsonb_typeof(n.ctx) <> 'object'
            OR NOT (n.ctx ? 'context_version')
            OR jsonb_typeof(n.ctx -> 'context_version') <> 'number'
            OR NOT (n.ctx ? 'selected_candidate')
            OR jsonb_typeof(n.ctx -> 'selected_candidate') <> 'object'
            OR EXISTS (
                SELECT 1 FROM jsonb_object_keys(n.ctx) AS k(key)
                WHERE k.key NOT IN (
                    'context_version','selected_candidate','candidate_weights','selected_weight',
                    'bandwidth','bandwidth_source','bandwidth_confidence','random_bypass',
                    'balanced_neutrality','algorithm_version','control_mode'
                )
            )
            OR EXISTS (
                SELECT 1 FROM jsonb_object_keys(n.ctx -> 'selected_candidate') AS k(key)
                WHERE k.key NOT IN (
                    'thread_id','issue_id','issue_number','effort_minutes','effort_band',
                    'effort_source','effort_confidence','effort_sample_count'
                )
            )
            OR NOT ((n.ctx -> 'selected_candidate') ? 'thread_id')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'thread_id') <> 'number'
            OR ((n.ctx -> 'selected_candidate') ? 'issue_id' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'issue_number' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_number') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_minutes' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_band' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_source' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') NOT IN ('string','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_confidence' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') NOT IN ('number','null'))
            OR ((n.ctx -> 'selected_candidate') ? 'effort_sample_count' AND jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') NOT IN ('number','null'))
            OR ((n.ctx ? 'candidate_weights') AND jsonb_typeof(n.ctx -> 'candidate_weights') NOT IN ('array','null'))
            OR ((n.ctx ? 'selected_weight') AND jsonb_typeof(n.ctx -> 'selected_weight') NOT IN ('number','null'))
            OR ((n.ctx ? 'bandwidth') AND jsonb_typeof(n.ctx -> 'bandwidth') NOT IN ('string','null'))
            OR ((n.ctx ? 'bandwidth_source') AND jsonb_typeof(n.ctx -> 'bandwidth_source') NOT IN ('string','null'))
            OR ((n.ctx ? 'bandwidth_confidence') AND jsonb_typeof(n.ctx -> 'bandwidth_confidence') NOT IN ('number','null'))
            OR ((n.ctx ? 'random_bypass') AND jsonb_typeof(n.ctx -> 'random_bypass') NOT IN ('boolean','null'))
            OR ((n.ctx ? 'balanced_neutrality') AND jsonb_typeof(n.ctx -> 'balanced_neutrality') NOT IN ('boolean','null'))
            OR ((n.ctx ? 'algorithm_version') AND jsonb_typeof(n.ctx -> 'algorithm_version') NOT IN ('string','null'))
            OR ((n.ctx ? 'control_mode') AND jsonb_typeof(n.ctx -> 'control_mode') NOT IN ('string','null'))
            OR EXISTS (
                SELECT 1
                FROM jsonb_array_elements(
                    CASE WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array' THEN n.ctx -> 'candidate_weights' ELSE '[]'::jsonb END
                ) AS cw(value)
                WHERE jsonb_typeof(cw.value) <> 'object'
                   OR EXISTS (
                       SELECT 1 FROM jsonb_object_keys(cw.value) AS ck(key)
                       WHERE ck.key NOT IN ('candidate_id','weight','reasons','factors')
                   )
                   OR NOT (cw.value ? 'candidate_id') OR jsonb_typeof(cw.value -> 'candidate_id') <> 'number'
                   OR NOT (cw.value ? 'weight') OR jsonb_typeof(cw.value -> 'weight') <> 'number'
                   OR NOT (cw.value ? 'reasons') OR jsonb_typeof(cw.value -> 'reasons') <> 'array'
                   OR NOT (cw.value ? 'factors') OR jsonb_typeof(cw.value -> 'factors') <> 'array'
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(cw.value -> 'reasons') r(v) WHERE jsonb_typeof(r.v) <> 'string')
                   OR EXISTS (SELECT 1 FROM jsonb_array_elements(cw.value -> 'factors') f(v) WHERE jsonb_typeof(f.v) <> 'string')
            )
          )
    )
    SELECT count(*) INTO bad_archive FROM bad;
    IF bad_archive > 0 THEN
        RAISE EXCEPTION 'recommendation_context backfill refused: % archive rows hold a non-null value that does not match the pinned shape; nothing was copied', bad_archive;
    END IF;

    -- Copy live events
    INSERT INTO public.event_recommendation_contexts (
        event_id, context_version,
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
        n.id,
        (n.ctx ->> 'context_version')::integer,
        ((n.ctx -> 'selected_candidate') ->> 'thread_id')::integer,
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'issue_id')::integer ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'issue_number'),
        CASE WHEN (n.ctx -> 'selected_candidate') ? 'issue_number' THEN (n.ctx -> 'selected_candidate') ->> 'issue_number' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_minutes'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_minutes')::double precision ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_band'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') = 'string' THEN (n.ctx -> 'selected_candidate') ->> 'effort_band' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_source'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') = 'string' THEN (n.ctx -> 'selected_candidate') ->> 'effort_source' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_confidence'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_confidence')::double precision ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_sample_count'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_sample_count')::integer ELSE NULL END,
        (n.ctx ? 'candidate_weights'),
        (NOT (n.ctx ? 'candidate_weights') OR jsonb_typeof(n.ctx -> 'candidate_weights') = 'null'),
        (n.ctx ? 'selected_weight'),
        CASE WHEN jsonb_typeof(n.ctx -> 'selected_weight') = 'number' THEN (n.ctx ->> 'selected_weight')::double precision ELSE NULL END,
        (n.ctx ? 'bandwidth'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth') = 'string' THEN n.ctx ->> 'bandwidth' ELSE NULL END,
        (n.ctx ? 'bandwidth_source'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth_source') = 'string' THEN n.ctx ->> 'bandwidth_source' ELSE NULL END,
        (n.ctx ? 'bandwidth_confidence'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth_confidence') = 'number' THEN (n.ctx ->> 'bandwidth_confidence')::double precision ELSE NULL END,
        (n.ctx ? 'random_bypass'),
        CASE WHEN jsonb_typeof(n.ctx -> 'random_bypass') = 'boolean' THEN (n.ctx ->> 'random_bypass')::boolean ELSE NULL END,
        (n.ctx ? 'balanced_neutrality'),
        CASE WHEN jsonb_typeof(n.ctx -> 'balanced_neutrality') = 'boolean' THEN (n.ctx ->> 'balanced_neutrality')::boolean ELSE NULL END,
        (n.ctx ? 'algorithm_version'),
        CASE WHEN jsonb_typeof(n.ctx -> 'algorithm_version') = 'string' THEN n.ctx ->> 'algorithm_version' ELSE NULL END,
        (n.ctx ? 'control_mode'),
        CASE WHEN jsonb_typeof(n.ctx -> 'control_mode') = 'string' THEN n.ctx ->> 'control_mode' ELSE NULL END
    FROM (
        SELECT e.id,
            CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
    ) n
    WHERE jsonb_typeof(n.ctx) = 'object'
    ON CONFLICT (event_id) DO NOTHING;

    INSERT INTO public.event_recommendation_context_candidate_weights (
        event_id, position, candidate_id, weight, reasons, factors
    )
    SELECT
        n.id,
        (cw.ordinality - 1)::integer,
        ((cw.value ->> 'candidate_id')::double precision)::integer,
        ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'reasons')),
        ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'factors'))
    FROM (
        SELECT e.id,
            CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
    ) n
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array' THEN n.ctx -> 'candidate_weights' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS cw(value, ordinality)
    WHERE jsonb_typeof(n.ctx) = 'object'
      AND jsonb_typeof(n.ctx -> 'candidate_weights') = 'array'
    ON CONFLICT (event_id, position) DO NOTHING;

    GET DIAGNOSTICS copied_live = ROW_COUNT;

    -- Copy archive rows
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
        n.history_record_id,
        (n.ctx ->> 'context_version')::integer,
        ((n.ctx -> 'selected_candidate') ->> 'thread_id')::integer,
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'issue_id')::integer ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'issue_number'),
        CASE WHEN (n.ctx -> 'selected_candidate') ? 'issue_number' THEN (n.ctx -> 'selected_candidate') ->> 'issue_number' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_minutes'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_minutes')::double precision ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_band'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') = 'string' THEN (n.ctx -> 'selected_candidate') ->> 'effort_band' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_source'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') = 'string' THEN (n.ctx -> 'selected_candidate') ->> 'effort_source' ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_confidence'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_confidence')::double precision ELSE NULL END,
        ((n.ctx -> 'selected_candidate') ? 'effort_sample_count'),
        CASE WHEN jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') = 'number' THEN ((n.ctx -> 'selected_candidate') ->> 'effort_sample_count')::integer ELSE NULL END,
        (n.ctx ? 'candidate_weights'),
        (NOT (n.ctx ? 'candidate_weights') OR jsonb_typeof(n.ctx -> 'candidate_weights') = 'null'),
        (n.ctx ? 'selected_weight'),
        CASE WHEN jsonb_typeof(n.ctx -> 'selected_weight') = 'number' THEN (n.ctx ->> 'selected_weight')::double precision ELSE NULL END,
        (n.ctx ? 'bandwidth'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth') = 'string' THEN n.ctx ->> 'bandwidth' ELSE NULL END,
        (n.ctx ? 'bandwidth_source'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth_source') = 'string' THEN n.ctx ->> 'bandwidth_source' ELSE NULL END,
        (n.ctx ? 'bandwidth_confidence'),
        CASE WHEN jsonb_typeof(n.ctx -> 'bandwidth_confidence') = 'number' THEN (n.ctx ->> 'bandwidth_confidence')::double precision ELSE NULL END,
        (n.ctx ? 'random_bypass'),
        CASE WHEN jsonb_typeof(n.ctx -> 'random_bypass') = 'boolean' THEN (n.ctx ->> 'random_bypass')::boolean ELSE NULL END,
        (n.ctx ? 'balanced_neutrality'),
        CASE WHEN jsonb_typeof(n.ctx -> 'balanced_neutrality') = 'boolean' THEN (n.ctx ->> 'balanced_neutrality')::boolean ELSE NULL END,
        (n.ctx ? 'algorithm_version'),
        CASE WHEN jsonb_typeof(n.ctx -> 'algorithm_version') = 'string' THEN n.ctx ->> 'algorithm_version' ELSE NULL END,
        (n.ctx ? 'control_mode'),
        CASE WHEN jsonb_typeof(n.ctx -> 'control_mode') = 'string' THEN n.ctx ->> 'control_mode' ELSE NULL END
    FROM (
        SELECT a.history_record_id,
            CASE
                WHEN jsonb_typeof(a.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((a.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((a.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE a.recommendation_context::jsonb
            END AS ctx
        FROM public.reader_history_events_archive a
        WHERE a.recommendation_context IS NOT NULL
    ) n
    WHERE jsonb_typeof(n.ctx) = 'object'
    ON CONFLICT (history_record_id) DO NOTHING;

    INSERT INTO public.reader_history_event_recommendation_context_candidate_weights (
        history_record_id, position, candidate_id, weight, reasons, factors
    )
    SELECT
        n.history_record_id,
        (cw.ordinality - 1)::integer,
        ((cw.value ->> 'candidate_id')::double precision)::integer,
        ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'reasons')),
        ARRAY(SELECT jsonb_array_elements_text(cw.value -> 'factors'))
    FROM (
        SELECT a.history_record_id,
            CASE
                WHEN jsonb_typeof(a.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((a.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((a.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE a.recommendation_context::jsonb
            END AS ctx
        FROM public.reader_history_events_archive a
        WHERE a.recommendation_context IS NOT NULL
    ) n
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array' THEN n.ctx -> 'candidate_weights' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS cw(value, ordinality)
    WHERE jsonb_typeof(n.ctx) = 'object'
      AND jsonb_typeof(n.ctx -> 'candidate_weights') = 'array'
    ON CONFLICT (history_record_id, position) DO NOTHING;

    GET DIAGNOSTICS copied_archive = ROW_COUNT;
    RAISE NOTICE 'recommendation_context backfill: copied live context rows, copied % archive candidate-weight rows', copied_archive;
END
$$;
