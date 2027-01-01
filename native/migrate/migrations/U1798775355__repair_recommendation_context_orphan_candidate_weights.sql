-- #8372 deploy-fix: repair orphaned recommendation context candidate weights
-- before release 1 typed backfill.
--
-- U1798775356__recommendation_context_typed_storage.sql copies
-- events.recommendation_context into typed tables whose candidate_id has a
-- foreign key to public.threads(id). It correctly refuses to proceed when a
-- live candidate_weights entry references a thread that no longer exists.
-- Production has historical live events whose candidate_weights still name
-- threads that were deleted after the event was recorded; that refusal blocks
-- deploy.
--
-- Remove only candidate_weights entries that have the exact pinned shape and
-- whose candidate_id thread no longer exists. Every event row, selected
-- candidate, other context field, every existing-thread candidate entry
-- (order, weight, reasons, factors), and every malformed entry or unknown key
-- remain untouched so U1798775356's existing guards still refuse truly
-- malformed shapes. Both stored shapes are handled: a JSON object and a JSON
-- string containing an object; the original stored shape is retained.
-- Archive rows are not touched because the archive typed candidate table keeps
-- dead thread ids as plain columns (V24 / #7598 rule) and U1798775356 does not
-- FK-check them.
--
-- This migration is idempotent and only updates rows that contain at least one
-- orphaned candidate weight. It no-ops when the JSON source column is absent
-- (already-migrated environments past release 2).

DO $$
DECLARE
    repaired_rows bigint := 0;
    removed_weights bigint := 0;
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'events'
          AND column_name = 'recommendation_context'
    ) THEN
        RAISE NOTICE
            'recommendation_context pre-backfill repair: source column absent, no-op (#8372)';
        RETURN;
    END IF;

    WITH normalized AS (
        SELECT
            e.ctid,
            e.id,
            CASE
                WHEN jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.recommendation_context::jsonb
            END AS ctx,
            (
                jsonb_typeof(e.recommendation_context::jsonb) = 'string'
                AND left(ltrim((e.recommendation_context::jsonb) #>> '{}'), 1) = '{'
            ) AS encoded_string
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
    ),
    candidates AS (
        SELECT
            n.ctid,
            n.id,
            n.ctx,
            n.encoded_string,
            cw.ordinality,
            cw.value,
            (
                jsonb_typeof(cw.value) = 'object'
                AND NOT EXISTS (
                    SELECT 1
                    FROM jsonb_object_keys(cw.value) AS ck(key)
                    WHERE ck.key NOT IN ('candidate_id','weight','reasons','factors')
                )
                AND (cw.value ? 'candidate_id')
                AND jsonb_typeof(cw.value -> 'candidate_id') = 'number'
                AND (cw.value ? 'weight')
                AND jsonb_typeof(cw.value -> 'weight') = 'number'
                AND (cw.value ? 'reasons')
                AND jsonb_typeof(cw.value -> 'reasons') = 'array'
                AND (cw.value ? 'factors')
                AND jsonb_typeof(cw.value -> 'factors') = 'array'
                AND NOT EXISTS (
                    SELECT 1
                    FROM jsonb_array_elements(cw.value -> 'reasons') AS r(v)
                    WHERE jsonb_typeof(r.v) <> 'string'
                )
                AND NOT EXISTS (
                    SELECT 1
                    FROM jsonb_array_elements(cw.value -> 'factors') AS f(v)
                    WHERE jsonb_typeof(f.v) <> 'string'
                )
                AND NOT EXISTS (
                    SELECT 1
                    FROM public.threads t
                    WHERE t.id = CASE
                        WHEN jsonb_typeof(cw.value) = 'object'
                         AND jsonb_typeof(cw.value -> 'candidate_id') = 'number'
                            THEN ((cw.value ->> 'candidate_id')::double precision)::integer
                        ELSE NULL
                    END
                )
            ) AS is_orphan
        FROM normalized n
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof(n.ctx) = 'object'
                  AND jsonb_typeof(n.ctx -> 'candidate_weights') = 'array'
                    THEN n.ctx -> 'candidate_weights'
                ELSE '[]'::jsonb
            END
        ) WITH ORDINALITY AS cw(value, ordinality)
        WHERE jsonb_typeof(n.ctx) = 'object'
          AND jsonb_typeof(n.ctx -> 'candidate_weights') = 'array'
    ),
    rebuilt AS (
        SELECT
            c.ctid,
            c.id,
            c.ctx,
            c.encoded_string,
            COALESCE(
                jsonb_agg(c.value ORDER BY c.ordinality)
                    FILTER (WHERE NOT c.is_orphan),
                '[]'::jsonb
            ) AS kept_weights,
            count(*) FILTER (WHERE c.is_orphan) AS removed_count
        FROM candidates c
        GROUP BY c.ctid, c.id, c.ctx, c.encoded_string
        HAVING count(*) FILTER (WHERE c.is_orphan) > 0
    ),
    updated AS (
        UPDATE public.events e
        SET recommendation_context = CASE
            WHEN r.encoded_string THEN
                to_jsonb(
                    jsonb_set(r.ctx, '{candidate_weights}', r.kept_weights, true)::text
                )::json
            ELSE
                jsonb_set(r.ctx, '{candidate_weights}', r.kept_weights, true)::json
        END
        FROM rebuilt r
        WHERE e.ctid = r.ctid
        RETURNING r.removed_count
    )
    SELECT count(*), COALESCE(sum(removed_count), 0)
    INTO repaired_rows, removed_weights
    FROM updated;

    RAISE NOTICE
        'recommendation_context pre-backfill repair: removed % orphan candidate weight(s) across % live event row(s) (#8372)',
        removed_weights,
        repaired_rows;
END
$$;
