-- Normalize recommendation_contexts.candidate_factors into typed rows (#7646).
--
-- Additive step only (owner rule 2026-12-20): the JSON column stays and this
-- migration never DROPs, ALTERs or UPDATEs an existing row. The drop step is the
-- linked drop issue in the #7656-#7662 series.
--
-- Pinned source shape (writer evidence, retired Python app at f74cd47):
--   app/schemas/recommendation_context.py::CandidateFactor
--     candidate_id: int, factors: list[str] = [], weight: float (ge=0),
--     effort_minutes: float | None, effort_band: str | None,
--     effort_source: str | None, effort_confidence: float | None,
--     effort_sample_count: int | None
--   app/services/roll_service.py writes factors=list(breakdown.factors)
--   app/momentum.py::MomentumCandidateWeight says
--     "candidate_id: The thread ID this weight applies to"
--     "factors: Stable compact reason codes explaining the bonus components."
--     factors: tuple[str, ...]
--   app/services/reading_effort.py::resolve_effort_band returns one of
--     light / balanced / deep / unknown
--   app/services/reading_effort.py::EstimateSource is one of
--     observed_issue / observed_thread / era_prior / unknown
-- So every `factors` element is a string reason code, and `candidate_id` is a
-- threads(id) reference (the target `position` is the JSON array index, 0-based).
--
-- Backfill: set-based INSERT ... SELECT ... ON CONFLICT DO NOTHING, so a replay
-- copies nothing twice. SQL NULL, the JSON value null and [] all mean "no
-- candidates" and normalize to zero rows; no candidate is lost by that
-- equivalence. Production holds 28 rows whose candidate_factors is the JSON
-- value null (#7670 deploy failure, 2026-12-21); the migration counts them in
-- a NOTICE and copies nothing for them. Every json_array_elements call reads
-- the column through a CASE that turns anything but an array into [], so it
-- never sees a scalar, whatever order the planner picks for the WHERE filter.
-- Two more production shapes are handled and counted in a NOTICE: elements
-- that predate the effort keys copy them as NULL (pydantic reads a missing
-- Optional key as None), and elements whose candidate_id names a deleted
-- thread are not copied, as the candidate_id ON DELETE CASCADE would have
-- removed them. Other elements that do not
-- match the pinned shape are counted and the migration RAISEs before copying
-- anything, rather than silently dropping them.
--
-- Transition: reads may move to these tables, but the JSON column remains the
-- rollback copy and every writer must keep writing both stores until the drop
-- issue removes the column and the dual write. At this head no Rust reader or
-- writer touches recommendation_contexts.candidate_factors (grep evidence in
-- the PR), so this migration is the whole transition surface.
--
-- Retention: both tables are children of recommendation_contexts and are
-- deleted with it (ON DELETE CASCADE); recommendation_contexts itself is
-- deleted with its event, so there is no separate purge path to add here.

CREATE TABLE IF NOT EXISTS public.recommendation_candidates (
    context_id integer NOT NULL,
    position integer NOT NULL,
    candidate_id integer NOT NULL,
    weight double precision NOT NULL,
    effort_minutes double precision,
    effort_band text,
    effort_source text,
    effort_confidence double precision,
    effort_sample_count integer,
    CONSTRAINT recommendation_candidates_pkey
        PRIMARY KEY (context_id, position),
    CONSTRAINT recommendation_candidates_context_id_fkey
        FOREIGN KEY (context_id) REFERENCES public.recommendation_contexts(id)
        ON DELETE CASCADE,
    CONSTRAINT recommendation_candidates_candidate_id_fkey
        FOREIGN KEY (candidate_id) REFERENCES public.threads(id)
        ON DELETE CASCADE,
    CONSTRAINT recommendation_candidates_weight_check CHECK (weight >= 0),
    CONSTRAINT recommendation_candidates_effort_band_check CHECK (
        effort_band IS NULL
        OR effort_band IN ('light', 'balanced', 'deep', 'unknown')
    ),
    CONSTRAINT recommendation_candidates_effort_source_check CHECK (
        effort_source IS NULL
        OR effort_source IN ('observed_issue', 'observed_thread', 'era_prior', 'unknown')
    ),
    CONSTRAINT recommendation_candidates_effort_confidence_check CHECK (
        effort_confidence IS NULL
        OR (effort_confidence >= 0 AND effort_confidence <= 1)
    ),
    CONSTRAINT recommendation_candidates_effort_sample_count_check CHECK (
        effort_sample_count IS NULL OR effort_sample_count >= 0
    )
);

-- R3 (#7590): every FK has an index whose leading column is the FK column.
-- (context_id, position) is the primary key, so it already leads the
-- context_id reference; candidate_id needs its own.
CREATE INDEX IF NOT EXISTS ix_recommendation_candidates_candidate_id
    ON public.recommendation_candidates USING btree (candidate_id);

CREATE TABLE IF NOT EXISTS public.recommendation_candidate_factors (
    context_id integer NOT NULL,
    position integer NOT NULL,
    factor_position integer NOT NULL,
    factor text NOT NULL,
    CONSTRAINT recommendation_candidate_factors_pkey
        PRIMARY KEY (context_id, position, factor_position),
    CONSTRAINT recommendation_candidate_factors_candidate_fkey
        FOREIGN KEY (context_id, position)
        REFERENCES public.recommendation_candidates(context_id, position)
        ON DELETE CASCADE
);

-- Refuse, before copying anything, any row that the pinned shape cannot hold.
-- The messages name the count so the PR/deploy log reports what would be lost.
DO $$
DECLARE
    invalid_contexts bigint;
    invalid_elements bigint;
    invalid_factor_elements bigint;
    orphan_candidates bigint;
    invalid_effort bigint;
    json_null_contexts bigint;
    missing_effort_elements bigint;
BEGIN
    SELECT count(*) INTO invalid_contexts
    FROM public.recommendation_contexts AS rc
    WHERE rc.candidate_factors IS NOT NULL
      AND json_typeof(rc.candidate_factors) NOT IN ('array', 'null');

    IF invalid_contexts > 0 THEN
        RAISE EXCEPTION
            'recommendation_candidates normalization refused: % recommendation_contexts rows hold a non-array candidate_factors; nothing was copied',
            invalid_contexts;
    END IF;

    SELECT count(*) INTO invalid_elements
    FROM public.recommendation_contexts AS rc
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    )
         WITH ORDINALITY AS element(value, ordinality)
    WHERE rc.candidate_factors IS NOT NULL
      AND (
           json_typeof(element.value) IS DISTINCT FROM 'object'
        OR json_typeof(element.value -> 'candidate_id') IS DISTINCT FROM 'number'
        OR (element.value ->> 'candidate_id') !~ '^-?[0-9]+$'
        OR json_typeof(element.value -> 'weight') IS DISTINCT FROM 'number'
        OR json_typeof(element.value -> 'factors') IS DISTINCT FROM 'array'
        OR coalesce(json_typeof(element.value -> 'effort_minutes'), 'missing')
            NOT IN ('number', 'null', 'missing')
        OR coalesce(json_typeof(element.value -> 'effort_band'), 'missing')
            NOT IN ('string', 'null', 'missing')
        OR coalesce(json_typeof(element.value -> 'effort_source'), 'missing')
            NOT IN ('string', 'null', 'missing')
        OR coalesce(json_typeof(element.value -> 'effort_confidence'), 'missing')
            NOT IN ('number', 'null', 'missing')
        OR coalesce(json_typeof(element.value -> 'effort_sample_count'), 'missing')
            NOT IN ('number', 'null', 'missing')
        OR (
            json_typeof(element.value -> 'effort_sample_count') = 'number'
            AND (element.value ->> 'effort_sample_count') !~ '^[0-9]+$'
        )
      );

    IF invalid_elements > 0 THEN
        RAISE EXCEPTION
            'recommendation_candidates normalization refused: % candidate_factors elements do not match the pinned CandidateFactor shape; nothing was copied',
            invalid_elements;
    END IF;

    SELECT count(*) INTO invalid_factor_elements
    FROM public.recommendation_contexts AS rc
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    ) AS element(value)
    CROSS JOIN LATERAL json_array_elements(
        CASE
            WHEN json_typeof(element.value -> 'factors') = 'array'
                THEN element.value -> 'factors'
            ELSE '[]'::json
        END
    ) AS factor(value)
    WHERE rc.candidate_factors IS NOT NULL
      AND json_typeof(factor.value) IS DISTINCT FROM 'string';

    IF invalid_factor_elements > 0 THEN
        RAISE EXCEPTION
            'recommendation_candidates normalization refused: % factors elements are not strings; nothing was copied',
            invalid_factor_elements;
    END IF;

    SELECT count(*) INTO invalid_effort
    FROM public.recommendation_contexts AS rc
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    ) AS element(value)
    WHERE rc.candidate_factors IS NOT NULL
      AND (
           (
               (element.value ->> 'effort_band') IS NOT NULL
               AND (element.value ->> 'effort_band')
                   NOT IN ('light', 'balanced', 'deep', 'unknown')
           )
        OR (
               (element.value ->> 'effort_source') IS NOT NULL
               AND (element.value ->> 'effort_source')
                   NOT IN ('observed_issue', 'observed_thread', 'era_prior', 'unknown')
           )
      );

    IF invalid_effort > 0 THEN
        RAISE EXCEPTION
            'recommendation_candidates normalization refused: % candidate_factors elements hold an effort band/source outside the documented CHECK sets; nothing was copied',
            invalid_effort;
    END IF;

    SELECT count(*) INTO orphan_candidates
    FROM public.recommendation_contexts AS rc
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    ) AS element(value)
    WHERE rc.candidate_factors IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM public.threads AS t
          WHERE t.id = (element.value ->> 'candidate_id')::integer
      );

    -- A candidate whose thread is gone is exactly a row that the
    -- candidate_id ON DELETE CASCADE would have removed had these tables
    -- existed when the thread was deleted. It is not copied; the count is
    -- reported and the JSON column keeps it as the rollback copy.
    RAISE NOTICE
        'recommendation_candidates normalization: % candidate_factors elements name a deleted thread and are not copied (candidate_id cascade)',
        orphan_candidates;

    SELECT count(*) INTO missing_effort_elements
    FROM public.recommendation_contexts AS rc
    CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    ) AS element(value)
    WHERE NOT (element.value::jsonb ?| ARRAY[
        'effort_minutes', 'effort_band', 'effort_source',
        'effort_confidence', 'effort_sample_count'
    ]);

    RAISE NOTICE
        'recommendation_candidates normalization: % candidate_factors elements predate the effort keys and copy them as NULL',
        missing_effort_elements;

    SELECT count(*) INTO json_null_contexts
    FROM public.recommendation_contexts AS rc
    WHERE json_typeof(rc.candidate_factors) = 'null';

    RAISE NOTICE
        'recommendation_candidates normalization: % recommendation_contexts rows hold the JSON value null and copy as zero candidates',
        json_null_contexts;
END;
$$;

INSERT INTO public.recommendation_candidates (
    context_id,
    position,
    candidate_id,
    weight,
    effort_minutes,
    effort_band,
    effort_source,
    effort_confidence,
    effort_sample_count
)
SELECT
    rc.id,
    (element.ordinality - 1)::integer,
    (element.value ->> 'candidate_id')::integer,
    (element.value ->> 'weight')::double precision,
    (element.value ->> 'effort_minutes')::double precision,
    element.value ->> 'effort_band',
    element.value ->> 'effort_source',
    (element.value ->> 'effort_confidence')::double precision,
    (element.value ->> 'effort_sample_count')::integer
FROM public.recommendation_contexts AS rc
CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    )
     WITH ORDINALITY AS element(value, ordinality)
WHERE rc.candidate_factors IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM public.threads AS t
      WHERE t.id = (element.value ->> 'candidate_id')::integer
  )
ON CONFLICT (context_id, position) DO NOTHING;

INSERT INTO public.recommendation_candidate_factors (
    context_id,
    position,
    factor_position,
    factor
)
SELECT
    rc.id,
    (element.ordinality - 1)::integer,
    (factor.ordinality - 1)::integer,
    factor.value #>> '{}'
FROM public.recommendation_contexts AS rc
CROSS JOIN LATERAL json_array_elements(
        CASE WHEN json_typeof(rc.candidate_factors) = 'array'
            THEN rc.candidate_factors ELSE '[]'::json END
    )
     WITH ORDINALITY AS element(value, ordinality)
CROSS JOIN LATERAL json_array_elements(element.value -> 'factors')
     WITH ORDINALITY AS factor(value, ordinality)
WHERE rc.candidate_factors IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM public.threads AS t
      WHERE t.id = (element.value ->> 'candidate_id')::integer
  )
ON CONFLICT (context_id, position, factor_position) DO NOTHING;
