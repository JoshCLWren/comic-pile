-- #7660: drop the recommendation_contexts.candidate_factors JSON column.
--
-- The additive move (#7646) copied the column into
-- recommendation_candidates / recommendation_candidate_factors and the app
-- no longer reads or writes the JSON column. This migration refuses to drop
-- while any row's JSON is not represented by the typed tables, then drops
-- exactly the listed column. Nothing else.

SET LOCAL lock_timeout = '5s';

DO $drop_guard$
DECLARE
    candidate_missing bigint;
    factor_missing bigint;
BEGIN
    WITH expected_candidates AS (
        SELECT
            rc.id AS context_id,
            (element.ordinality - 1)::integer AS position,
            (element.value ->> 'candidate_id')::integer AS candidate_id,
            (element.value ->> 'weight')::double precision AS weight,
            (element.value ->> 'effort_minutes')::double precision AS effort_minutes,
            element.value ->> 'effort_band' AS effort_band,
            element.value ->> 'effort_source' AS effort_source,
            (element.value ->> 'effort_confidence')::double precision AS effort_confidence,
            (element.value ->> 'effort_sample_count')::integer AS effort_sample_count
        FROM public.recommendation_contexts AS rc
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(rc.candidate_factors) = 'array'
                 THEN rc.candidate_factors ELSE '[]'::json END
        ) WITH ORDINALITY AS element(value, ordinality)
        WHERE rc.candidate_factors IS NOT NULL
          AND json_typeof(rc.candidate_factors) = 'array'
          AND EXISTS (
              SELECT 1 FROM public.threads AS t
              WHERE t.id = (element.value ->> 'candidate_id')::integer
          )
    ),
    actual_candidates AS (
        SELECT
            context_id,
            position,
            candidate_id,
            weight,
            effort_minutes,
            effort_band,
            effort_source,
            effort_confidence,
            effort_sample_count
        FROM public.recommendation_candidates
    ),
    expected_factors AS (
        SELECT
            rc.id AS context_id,
            (element.ordinality - 1)::integer AS position,
            (factor.ordinality - 1)::integer AS factor_position,
            factor.value #>> '{}' AS factor
        FROM public.recommendation_contexts AS rc
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(rc.candidate_factors) = 'array'
                 THEN rc.candidate_factors ELSE '[]'::json END
        ) WITH ORDINALITY AS element(value, ordinality)
        CROSS JOIN LATERAL json_array_elements(element.value -> 'factors')
            WITH ORDINALITY AS factor(value, ordinality)
        WHERE rc.candidate_factors IS NOT NULL
          AND json_typeof(rc.candidate_factors) = 'array'
          AND EXISTS (
              SELECT 1 FROM public.threads AS t
              WHERE t.id = (element.value ->> 'candidate_id')::integer
          )
    ),
    actual_factors AS (
        SELECT
            context_id,
            position,
            factor_position,
            factor
        FROM public.recommendation_candidate_factors
    )
    SELECT
        (SELECT count(*) FROM (SELECT * FROM expected_candidates
                               EXCEPT SELECT * FROM actual_candidates) AS d1)
      + (SELECT count(*) FROM (SELECT * FROM actual_candidates
                               EXCEPT SELECT * FROM expected_candidates) AS d2)
        AS candidate_missing,
        (SELECT count(*) FROM (SELECT * FROM expected_factors
                               EXCEPT SELECT * FROM actual_factors) AS d3)
      + (SELECT count(*) FROM (SELECT * FROM actual_factors
                               EXCEPT SELECT * FROM expected_factors) AS d4)
        AS factor_missing
    INTO candidate_missing, factor_missing;
    IF candidate_missing > 0 OR factor_missing > 0 THEN
        RAISE EXCEPTION
            'refusing to drop recommendation_contexts.candidate_factors: % candidate row(s) missing or not represented, % factor row(s) missing or not represented',
            candidate_missing,
            factor_missing;
    END IF;
END
$drop_guard$;

ALTER TABLE public.recommendation_contexts DROP COLUMN candidate_factors;
