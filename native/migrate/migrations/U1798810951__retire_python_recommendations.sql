-- The retired Python scorer last stored a context on 2026-11-20.
-- This is a retirement, not a lossless conversion. The legacy candidate
-- effort, ordering and scores differ from the preserved event projections.
-- The original Neon copy matched all 787 contexts including their children.
SET LOCAL lock_timeout = '5s';
SET LOCAL TIME ZONE 'UTC';
SET LOCAL extra_float_digits = 1;

LOCK TABLE public.recommendation_contexts,
           public.recommendation_candidates,
           public.recommendation_candidate_factors IN ACCESS EXCLUSIVE MODE;

DO $retire$
DECLARE
    fingerprint text;
BEGIN
    -- Both child tables have enforced FKs. Include every field and order
    -- both child collections by their keys to avoid physical ordering drift.
    SELECT md5(string_agg(sig, ',' ORDER BY id)) INTO fingerprint
        FROM (
            SELECT c.id, md5(to_jsonb(c)::text
                || coalesce((SELECT string_agg(to_jsonb(x)::text, ',' ORDER BY x.position)
                             FROM public.recommendation_candidates x WHERE x.context_id = c.id), '')
                || coalesce((SELECT string_agg(to_jsonb(f)::text, ',' ORDER BY f.position, f.factor_position)
                             FROM public.recommendation_candidate_factors f WHERE f.context_id = c.id), '')
            ) AS sig
            FROM public.recommendation_contexts c
        ) AS audited;

    IF fingerprint IS NOT NULL THEN
        IF fingerprint <> '8bbf5192d8d6e2caa7dd4973e5078a47' THEN
            RAISE EXCEPTION 'Unexpected legacy recommendation data, review before retiring';
        END IF;

        IF EXISTS (
            SELECT FROM public.recommendation_contexts legacy
            WHERE NOT EXISTS (
                SELECT FROM public.event_recommendation_contexts current_context
                WHERE current_context.event_id = legacy.event_id
            )
        ) THEN
            RAISE EXCEPTION 'Missing event recommendation context, refusing retirement';
        END IF;
    END IF;
END;
$retire$;

DROP TABLE public.recommendation_candidate_factors,
           public.recommendation_candidates,
           public.recommendation_contexts RESTRICT;
