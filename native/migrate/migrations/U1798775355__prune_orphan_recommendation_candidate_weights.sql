-- #8372 deploy-fix: prune orphaned recommendation candidate weights before the
-- release 1 typed backfill.
--
-- U1798775356__recommendation_context_typed_storage.sql copies
-- recommendation_context.candidate_weights into
-- event_recommendation_context_candidate_weights, whose candidate_id has a
-- foreign key to public.threads(id). Production has historical live events
-- whose candidate_weights still name threads that were deleted before that FK
-- existed; the backfill correctly refuses those rows, which blocks deploy.
--
-- Remove only the dangling candidate-weight entries (candidate_id values whose
-- thread row no longer exists). The context row and every valid candidate
-- weight remain, in their original order. Archive rows are not touched because
-- the archive typed table keeps dead thread ids as plain columns (V24 / #7598
-- rule) and U1798775356 does not FK-check them.
--
-- This migration is idempotent and only updates rows that contain at least one
-- orphaned candidate weight. It no-ops when the JSON source column is absent
-- (already-migrated environments past release 2).

DO $$
DECLARE
    pruned_rows bigint := 0;
    pruned_ids bigint := 0;
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'events'
          AND column_name = 'recommendation_context'
    ) THEN
        RAISE NOTICE
            'recommendation_context pre-backfill prune: source column absent, no-op (#8372)';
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
            END AS ctx
        FROM public.events e
        WHERE e.recommendation_context IS NOT NULL
    ),
    candidates AS (
        SELECT
            n.ctid,
            n.id,
            n.ctx,
            cw.ordinality,
            cw.value
        FROM normalized n
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof(n.ctx -> 'candidate_weights') = 'array'
                    THEN n.ctx -> 'candidate_weights'
                ELSE '[]'::jsonb
            END
        ) WITH ORDINALITY AS cw(value, ordinality)
        WHERE jsonb_typeof(n.ctx) = 'object'
    ),
    rebuilt AS (
        SELECT
            c.ctid,
            c.id,
            c.ctx,
            COALESCE(
                jsonb_agg(c.value ORDER BY c.ordinality)
                    FILTER (
                        WHERE NOT (
                            jsonb_typeof(c.value -> 'candidate_id') = 'number'
                            AND NOT EXISTS (
                                SELECT 1
                                FROM public.threads t
                                WHERE t.id = ((c.value ->> 'candidate_id')::double precision)::integer
                            )
                        )
                    ),
                '[]'::jsonb
            ) AS kept_weights,
            count(*) FILTER (
                WHERE jsonb_typeof(c.value -> 'candidate_id') = 'number'
                  AND NOT EXISTS (
                      SELECT 1
                      FROM public.threads t
                      WHERE t.id = ((c.value ->> 'candidate_id')::double precision)::integer
                  )
            ) AS orphan_count
        FROM candidates c
        GROUP BY c.ctid, c.id, c.ctx
        HAVING count(*) FILTER (
            WHERE jsonb_typeof(c.value -> 'candidate_id') = 'number'
              AND NOT EXISTS (
                  SELECT 1
                  FROM public.threads t
                  WHERE t.id = ((c.value ->> 'candidate_id')::double precision)::integer
              )
        ) > 0
    ),
    updated AS (
        UPDATE public.events e
        SET recommendation_context = jsonb_set(
            r.ctx,
            '{candidate_weights}',
            r.kept_weights,
            true
        )::json
        FROM rebuilt r
        WHERE e.ctid = r.ctid
        RETURNING r.orphan_count
    )
    SELECT count(*), COALESCE(sum(orphan_count), 0)
    INTO pruned_rows, pruned_ids
    FROM updated;

    RAISE NOTICE
        'recommendation_context pre-backfill prune: removed % orphan candidate weight(s) across % live event row(s) (#8372)',
        pruned_ids,
        pruned_rows;
END
$$;