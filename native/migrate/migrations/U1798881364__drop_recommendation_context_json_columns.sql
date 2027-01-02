-- #8272 release 2 of 2: drop the recommendation context JSON columns.
--
-- Release 1 (#8363, U1798775356) added the typed tables
-- event_recommendation_contexts, event_recommendation_context_candidate_weights,
-- reader_history_event_recommendation_contexts and
-- reader_history_event_recommendation_context_candidate_weights, copied every
-- stored JSON value into them, and made archiving and the archive row-json
-- reader dual-write and dual-read the typed copy. The JSON columns stayed as
-- the rollback copy. Release 1 is deployed and verified in production
-- (Deploy Production run 53135800511 on main e200ba0, applied 2027-01-01T12:07:56Z).
--
-- This migration re-runs the copy so any context written after release 1 has a
-- typed row, refuses to drop while any non-null JSON value lacks a typed row
-- or fails to reconstruct from it exactly, then drops exactly
-- events.recommendation_context and reader_history_events_archive.recommendation_context.
-- The archive writer keeps dual-writing the typed copy from the payload it
-- receives (a no-op once the column is gone) and keeps the fallback that
-- copies live typed rows, because the delete trigger archives BEFORE the
-- events ON DELETE CASCADE removes them. The archive row-json reader serves
-- the typed copy only. Nothing else is dropped.

SET LOCAL lock_timeout = '5s';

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
            OR NOT ((n.ctx -> 'selected_candidate') ? 'issue_id')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'issue_number')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_number') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_minutes')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_band')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_source')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_confidence')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_sample_count')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') NOT IN ('number','null')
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
            OR NOT ((n.ctx -> 'selected_candidate') ? 'issue_id')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_id') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'issue_number')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'issue_number') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_minutes')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_minutes') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_band')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_band') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_source')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_source') NOT IN ('string','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_confidence')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_confidence') NOT IN ('number','null')
            OR NOT ((n.ctx -> 'selected_candidate') ? 'effort_sample_count')
            OR jsonb_typeof((n.ctx -> 'selected_candidate') -> 'effort_sample_count') NOT IN ('number','null')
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

    -- Refuse if any live candidate id would be lost because the referenced thread no longer exists.
    IF EXISTS (
        SELECT 1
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
        ) AS cw(value)
        WHERE jsonb_typeof(n.ctx) = 'object'
          AND jsonb_typeof(cw.value -> 'candidate_id') = 'number'
          AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = ((cw.value ->> 'candidate_id')::double precision)::integer)
    ) THEN
        RAISE EXCEPTION 'recommendation_context backfill refused: a live candidate weight references a missing thread; nothing was copied';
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
        ((cw.value ->> 'weight')::double precision),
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
        ((cw.value ->> 'weight')::double precision),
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

-- Guard: refuse the drop unless every non-null JSON value is present in the
-- typed tables and reconstructs from them exactly. Nothing is discarded or
-- silently defaulted: unmapped keys/values fail the release-1 shape check
-- above, missing rows and reconstruction mismatches fail here.
DO $$
DECLARE
    missing_live bigint;
    missing_archive bigint;
    mismatch_live bigint;
    mismatch_archive bigint;
BEGIN
    SELECT count(*) INTO missing_live
    FROM public.events e
    WHERE e.recommendation_context IS NOT NULL
      AND jsonb_typeof(e.recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1 FROM public.event_recommendation_contexts t WHERE t.event_id = e.id);
    IF missing_live > 0 THEN
        RAISE EXCEPTION 'refusing to drop events.recommendation_context: % live event(s) hold a non-null context with no typed row (#8272); run the copy first', missing_live;
    END IF;

    SELECT count(*) INTO missing_archive
    FROM public.reader_history_events_archive a
    WHERE a.recommendation_context IS NOT NULL
      AND jsonb_typeof(a.recommendation_context::jsonb) <> 'null'
      AND NOT EXISTS (
          SELECT 1 FROM public.reader_history_event_recommendation_contexts t WHERE t.history_record_id = a.history_record_id);
    IF missing_archive > 0 THEN
        RAISE EXCEPTION 'refusing to drop reader_history_events_archive.recommendation_context: % archive row(s) hold a non-null context with no typed row (#8272); run the copy first', missing_archive;
    END IF;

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
    ), rebuilt AS (
        SELECT n.id, n.ctx,
            jsonb_build_object(
                'context_version', c.context_version,
                'selected_candidate', jsonb_build_object(
                    'thread_id', c.sc_thread_id,
                    'issue_id', c.sc_issue_id,
                    'issue_number', to_jsonb(c.sc_issue_number),
                    'effort_minutes', to_jsonb((c.sc_effort_minutes::numeric) + 0.0),
                    'effort_band', to_jsonb(c.sc_effort_band),
                    'effort_source', to_jsonb(c.sc_effort_source),
                    'effort_confidence', to_jsonb((c.sc_effort_confidence::numeric) + 0.0),
                    'effort_sample_count', to_jsonb(c.sc_effort_sample_count)
                )
            )
            || CASE WHEN c.has_candidate_weights THEN
                jsonb_build_object('candidate_weights', CASE WHEN c.candidate_weights_is_null THEN 'null'::jsonb ELSE COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'candidate_id', cw.candidate_id,
                        'weight', to_jsonb((cw.weight::numeric) + 0.0),
                        'reasons', to_jsonb(cw.reasons),
                        'factors', to_jsonb(cw.factors)
                    ) ORDER BY cw.position)
                    FROM public.event_recommendation_context_candidate_weights cw
                    WHERE cw.event_id = c.event_id
                ), '[]'::jsonb) END)
               ELSE '{}'::jsonb END
            || CASE WHEN c.has_selected_weight THEN jsonb_build_object('selected_weight', to_jsonb((c.selected_weight::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth THEN jsonb_build_object('bandwidth', to_jsonb(c.bandwidth)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_source THEN jsonb_build_object('bandwidth_source', to_jsonb(c.bandwidth_source)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_confidence THEN jsonb_build_object('bandwidth_confidence', to_jsonb((c.bandwidth_confidence::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_random_bypass THEN jsonb_build_object('random_bypass', to_jsonb(c.random_bypass)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_balanced_neutrality THEN jsonb_build_object('balanced_neutrality', to_jsonb(c.balanced_neutrality)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_algorithm_version THEN jsonb_build_object('algorithm_version', to_jsonb(c.algorithm_version)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_control_mode THEN jsonb_build_object('control_mode', to_jsonb(c.control_mode)) ELSE '{}'::jsonb END
            AS typed
        FROM normalized n
        JOIN public.event_recommendation_contexts c ON c.event_id = n.id
        WHERE jsonb_typeof(n.ctx) = 'object'
    )
    SELECT count(*) INTO mismatch_live FROM rebuilt WHERE typed IS DISTINCT FROM ctx;
    IF mismatch_live > 0 THEN
        RAISE EXCEPTION 'refusing to drop events.recommendation_context: % live event(s) hold a JSON value that does not match its typed row (#8272); resolve the mismatch rather than discard it', mismatch_live;
    END IF;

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
    ), rebuilt AS (
        SELECT n.history_record_id, n.ctx,
            jsonb_build_object(
                'context_version', c.context_version,
                'selected_candidate', jsonb_build_object(
                    'thread_id', c.sc_thread_id,
                    'issue_id', c.sc_issue_id,
                    'issue_number', to_jsonb(c.sc_issue_number),
                    'effort_minutes', to_jsonb((c.sc_effort_minutes::numeric) + 0.0),
                    'effort_band', to_jsonb(c.sc_effort_band),
                    'effort_source', to_jsonb(c.sc_effort_source),
                    'effort_confidence', to_jsonb((c.sc_effort_confidence::numeric) + 0.0),
                    'effort_sample_count', to_jsonb(c.sc_effort_sample_count)
                )
            )
            || CASE WHEN c.has_candidate_weights THEN
                jsonb_build_object('candidate_weights', CASE WHEN c.candidate_weights_is_null THEN 'null'::jsonb ELSE COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'candidate_id', cw.candidate_id,
                        'weight', to_jsonb((cw.weight::numeric) + 0.0),
                        'reasons', to_jsonb(cw.reasons),
                        'factors', to_jsonb(cw.factors)
                    ) ORDER BY cw.position)
                    FROM public.reader_history_event_recommendation_context_candidate_weights cw
                    WHERE cw.history_record_id = c.history_record_id
                ), '[]'::jsonb) END)
               ELSE '{}'::jsonb END
            || CASE WHEN c.has_selected_weight THEN jsonb_build_object('selected_weight', to_jsonb((c.selected_weight::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth THEN jsonb_build_object('bandwidth', to_jsonb(c.bandwidth)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_source THEN jsonb_build_object('bandwidth_source', to_jsonb(c.bandwidth_source)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_confidence THEN jsonb_build_object('bandwidth_confidence', to_jsonb((c.bandwidth_confidence::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_random_bypass THEN jsonb_build_object('random_bypass', to_jsonb(c.random_bypass)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_balanced_neutrality THEN jsonb_build_object('balanced_neutrality', to_jsonb(c.balanced_neutrality)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_algorithm_version THEN jsonb_build_object('algorithm_version', to_jsonb(c.algorithm_version)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_control_mode THEN jsonb_build_object('control_mode', to_jsonb(c.control_mode)) ELSE '{}'::jsonb END
            AS typed
        FROM normalized n
        JOIN public.reader_history_event_recommendation_contexts c ON c.history_record_id = n.history_record_id
        WHERE jsonb_typeof(n.ctx) = 'object'
    )
    SELECT count(*) INTO mismatch_archive FROM rebuilt WHERE typed IS DISTINCT FROM ctx;
    IF mismatch_archive > 0 THEN
        RAISE EXCEPTION 'refusing to drop reader_history_events_archive.recommendation_context: % archive row(s) hold a JSON value that does not match its typed row (#8272); resolve the mismatch rather than discard it', mismatch_archive;
    END IF;
END
$$;

ALTER TABLE public.events DROP COLUMN recommendation_context;
ALTER TABLE public.reader_history_events_archive DROP COLUMN recommendation_context;

-- Archive writer: typed copies only; the JSON payload branch stays as a
-- harmless no-op, the live-typed-row fallback is the production path.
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
$$;

-- Archive row-json reader: typed copy only.
CREATE OR REPLACE FUNCTION public.reader_history_events_row_json(p_history_id bigint)
RETURNS jsonb
LANGUAGE plpgsql
STABLE
AS $$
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
                    'effort_minutes', to_jsonb((c.sc_effort_minutes::numeric) + 0.0),
                    'effort_band', to_jsonb(c.sc_effort_band),
                    'effort_source', to_jsonb(c.sc_effort_source),
                    'effort_confidence', to_jsonb((c.sc_effort_confidence::numeric) + 0.0),
                    'effort_sample_count', to_jsonb(c.sc_effort_sample_count)
                )
            )
            || CASE WHEN c.has_candidate_weights THEN
                jsonb_build_object('candidate_weights', CASE WHEN c.candidate_weights_is_null THEN 'null'::jsonb ELSE COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'candidate_id', cw.candidate_id,
                        'weight', to_jsonb((cw.weight::numeric) + 0.0),
                        'reasons', to_jsonb(cw.reasons),
                        'factors', to_jsonb(cw.factors)
                    ) ORDER BY cw.position)
                    FROM public.reader_history_event_recommendation_context_candidate_weights cw
                    WHERE cw.history_record_id = c.history_record_id
                ), '[]'::jsonb) END)
               ELSE '{}'::jsonb END
            || CASE WHEN c.has_selected_weight THEN jsonb_build_object('selected_weight', to_jsonb((c.selected_weight::numeric) + 0.0)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth THEN jsonb_build_object('bandwidth', to_jsonb(c.bandwidth)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_source THEN jsonb_build_object('bandwidth_source', to_jsonb(c.bandwidth_source)) ELSE '{}'::jsonb END
            || CASE WHEN c.has_bandwidth_confidence THEN jsonb_build_object('bandwidth_confidence', to_jsonb((c.bandwidth_confidence::numeric) + 0.0)) ELSE '{}'::jsonb END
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
$$;

-- Archive rows stay insert-only; the dropped column no longer needs an
-- immutability exemption.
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
