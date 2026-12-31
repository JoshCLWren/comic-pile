-- #8305 deploy-fix: prune orphaned rolling recommendation candidate ids before
-- release 1 typed backfill.
--
-- U1798563259__rolling_recommendation_context_typed_storage.sql copies
-- bounded_candidate_ids into a typed table whose candidate_thread_id has a
-- foreign key to public.threads(id). Production has historical live events whose
-- bounded_candidate_ids still name threads that were deleted before that FK
-- existed; the backfill correctly refuses those rows, which blocks deploy.
--
-- Remove only the dangling candidate ids (thread rows that no longer exist).
-- The context row and every valid candidate remain. Archive rows are not
-- touched because the archive typed table keeps dead thread ids as plain columns
-- (V24 / #7598 rule) and U1798563259 does not FK-check them.
--
-- This migration is idempotent and only updates rows that contain at least one
-- orphaned candidate id. It no-ops when the JSON source column is absent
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
          AND column_name = 'rolling_recommendation_context'
    ) THEN
        RAISE NOTICE
            'rolling_recommendation_context pre-backfill prune: source column absent, no-op (#8305)';
        RETURN;
    END IF;

    WITH normalized AS (
        SELECT
            e.ctid,
            e.id,
            CASE
                WHEN jsonb_typeof(e.rolling_recommendation_context::jsonb) = 'string'
                     AND left(ltrim((e.rolling_recommendation_context::jsonb) #>> '{}'), 1) = '{'
                    THEN ((e.rolling_recommendation_context::jsonb) #>> '{}')::jsonb
                ELSE e.rolling_recommendation_context::jsonb
            END AS ctx
        FROM public.events e
        WHERE e.rolling_recommendation_context IS NOT NULL
    ),
    candidates AS (
        SELECT
            n.ctid,
            n.id,
            n.ctx,
            cand.ordinality,
            cand.value
        FROM normalized n
        CROSS JOIN LATERAL jsonb_array_elements(
            CASE
                WHEN jsonb_typeof(n.ctx -> 'bounded_candidate_ids') = 'array'
                    THEN n.ctx -> 'bounded_candidate_ids'
                ELSE '[]'::jsonb
            END
        ) WITH ORDINALITY AS cand(value, ordinality)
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
                            jsonb_typeof(c.value) = 'number'
                            AND NOT EXISTS (
                                SELECT 1
                                FROM public.threads t
                                WHERE t.id = (c.value #>> '{}')::integer
                            )
                        )
                    ),
                '[]'::jsonb
            ) AS kept_candidates,
            count(*) FILTER (
                WHERE jsonb_typeof(c.value) = 'number'
                  AND NOT EXISTS (
                      SELECT 1
                      FROM public.threads t
                      WHERE t.id = (c.value #>> '{}')::integer
                  )
            ) AS orphan_count
        FROM candidates c
        GROUP BY c.ctid, c.id, c.ctx
        HAVING count(*) FILTER (
            WHERE jsonb_typeof(c.value) = 'number'
              AND NOT EXISTS (
                  SELECT 1
                  FROM public.threads t
                  WHERE t.id = (c.value #>> '{}')::integer
              )
        ) > 0
    ),
    updated AS (
        UPDATE public.events e
        SET rolling_recommendation_context = jsonb_set(
            r.ctx,
            '{bounded_candidate_ids}',
            r.kept_candidates,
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
        'rolling_recommendation_context pre-backfill prune: removed % orphan candidate id(s) across % live event row(s) (#8305)',
        pruned_ids,
        pruned_rows;
END
$$;
