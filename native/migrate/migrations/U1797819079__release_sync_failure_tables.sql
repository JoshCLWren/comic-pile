-- Normalize release_sync_runs.failures / user_failures into typed rows (#7655).
--
-- Step 1 of 2: additive only. This migration creates the typed destination and
-- copies both legacy JSON arrays into it. Nothing here drops, updates or
-- deletes a release_sync_runs row, and both JSON columns stay until the drop
-- issue (#7662) removes them after every reader is cut over.
--
-- The writer (native/roll-service/src/release_sync.rs) produces exactly two
-- failure kinds: per-source failures (source_id, nullable reading_list_id,
-- thread_id, volume_id, error) and per-owner failures (user_id, error). The
-- typed table stores every one of those fields so the status endpoint can
-- rebuild the same arrays, plus one ordinal per kind to preserve array order.
-- occurred_at is the run's finished_at: the JSON carried no per-failure time.
--
-- Rows whose JSON does not parse into that shape are refused with a counted
-- error instead of being copied lossily. The backfill is set-based and
-- idempotent: INSERT ... SELECT ... ON CONFLICT DO NOTHING; a rerun inserts
-- nothing and never rewrites a row the application already wrote.

DO $release_sync_failure_guard$
DECLARE
    malformed_runs bigint;
    first_run_id bigint;
BEGIN
    SELECT count(*), min(r.id)
    INTO malformed_runs, first_run_id
    FROM public.release_sync_runs r
    WHERE CASE
        WHEN jsonb_typeof(r.failures) IS DISTINCT FROM 'array' THEN true
        WHEN jsonb_typeof(r.user_failures) IS DISTINCT FROM 'array' THEN true
        ELSE
            EXISTS (
                SELECT 1
                FROM jsonb_array_elements(r.failures) AS item(value)
                WHERE NOT (
                    jsonb_typeof(item.value) = 'object'
                    AND item.value ?& ARRAY['source_id', 'reading_list_id', 'thread_id', 'volume_id', 'error']
                    AND item.value - 'source_id' - 'reading_list_id' - 'thread_id' - 'volume_id' - 'error' = '{}'::jsonb
                    AND CASE jsonb_typeof(item.value->'source_id')
                        WHEN 'number' THEN
                            (item.value->>'source_id')::numeric BETWEEN -2147483648 AND 2147483647
                            AND (item.value->>'source_id')::numeric = trunc((item.value->>'source_id')::numeric)
                        ELSE false
                    END
                    AND CASE jsonb_typeof(item.value->'reading_list_id')
                        WHEN 'null' THEN true
                        WHEN 'number' THEN
                            (item.value->>'reading_list_id')::numeric BETWEEN -2147483648 AND 2147483647
                            AND (item.value->>'reading_list_id')::numeric = trunc((item.value->>'reading_list_id')::numeric)
                        ELSE false
                    END
                    AND CASE jsonb_typeof(item.value->'thread_id')
                        WHEN 'number' THEN
                            (item.value->>'thread_id')::numeric BETWEEN -2147483648 AND 2147483647
                            AND (item.value->>'thread_id')::numeric = trunc((item.value->>'thread_id')::numeric)
                        ELSE false
                    END
                    AND CASE jsonb_typeof(item.value->'volume_id')
                        WHEN 'number' THEN
                            (item.value->>'volume_id')::numeric BETWEEN -2147483648 AND 2147483647
                            AND (item.value->>'volume_id')::numeric = trunc((item.value->>'volume_id')::numeric)
                        ELSE false
                    END
                    AND jsonb_typeof(item.value->'error') = 'string'
                )
            )
            OR EXISTS (
                SELECT 1
                FROM jsonb_array_elements(r.user_failures) AS item(value)
                WHERE NOT (
                    jsonb_typeof(item.value) = 'object'
                    AND item.value ?& ARRAY['user_id', 'error']
                    AND item.value - 'user_id' - 'error' = '{}'::jsonb
                    AND CASE jsonb_typeof(item.value->'user_id')
                        WHEN 'number' THEN
                            (item.value->>'user_id')::numeric BETWEEN -2147483648 AND 2147483647
                            AND (item.value->>'user_id')::numeric = trunc((item.value->>'user_id')::numeric)
                        ELSE false
                    END
                    AND jsonb_typeof(item.value->'error') = 'string'
                )
            )
    END;

    IF malformed_runs > 0 THEN
        RAISE EXCEPTION
            'release sync failure normalization: % release_sync_runs row(s) do not parse into the typed shape (first run id %)',
            malformed_runs, first_run_id;
    END IF;
END
$release_sync_failure_guard$;

CREATE TABLE public.release_sync_run_failures (
    id bigserial PRIMARY KEY,
    run_id bigint NOT NULL
        REFERENCES public.release_sync_runs (id) ON DELETE CASCADE,
    kind text NOT NULL,
    ordinal integer NOT NULL,
    user_id integer
        REFERENCES public.users (id) ON DELETE CASCADE,
    source_id integer
        REFERENCES public.thread_release_follows (id) ON DELETE CASCADE,
    reading_list_id integer
        REFERENCES public.custom_cbl_lists (id) ON DELETE CASCADE,
    thread_id integer
        REFERENCES public.threads (id) ON DELETE CASCADE,
    volume_id integer,
    message text NOT NULL,
    occurred_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_release_sync_run_failures_kind
        CHECK (kind IN ('source', 'user')),
    CONSTRAINT ck_release_sync_run_failures_ordinal
        CHECK (ordinal > 0),
    CONSTRAINT ck_release_sync_run_failures_shape
        CHECK (
            (kind = 'source'
                AND user_id IS NULL
                AND source_id IS NOT NULL
                AND thread_id IS NOT NULL
                AND volume_id IS NOT NULL)
            OR
            (kind = 'user'
                AND user_id IS NOT NULL
                AND source_id IS NULL
                AND reading_list_id IS NULL
                AND thread_id IS NULL
                AND volume_id IS NULL)
        ),
    CONSTRAINT uq_release_sync_run_failures_ordinal
        UNIQUE (run_id, kind, ordinal)
);

-- ComicVine volume ids are provider-owned, never local rows (ADR R2).
COMMENT ON COLUMN public.release_sync_run_failures.volume_id IS 'external-id';

-- uq_release_sync_run_failures_ordinal leads with run_id, which is also the
-- covering index for that foreign key (ADR R3). Every other reference gets
-- its own leading index.
CREATE INDEX ix_release_sync_run_failures_user_id
    ON public.release_sync_run_failures (user_id)
    WHERE user_id IS NOT NULL;
CREATE INDEX ix_release_sync_run_failures_source_id
    ON public.release_sync_run_failures (source_id)
    WHERE source_id IS NOT NULL;
CREATE INDEX ix_release_sync_run_failures_reading_list_id
    ON public.release_sync_run_failures (reading_list_id)
    WHERE reading_list_id IS NOT NULL;
CREATE INDEX ix_release_sync_run_failures_thread_id
    ON public.release_sync_run_failures (thread_id)
    WHERE thread_id IS NOT NULL;

INSERT INTO public.release_sync_run_failures (
    run_id,
    kind,
    ordinal,
    source_id,
    reading_list_id,
    thread_id,
    volume_id,
    message,
    occurred_at
)
SELECT
    r.id,
    'source',
    item.ordinality::integer,
    (item.value->>'source_id')::integer,
    (item.value->>'reading_list_id')::integer,
    (item.value->>'thread_id')::integer,
    (item.value->>'volume_id')::integer,
    item.value->>'error',
    r.finished_at
FROM public.release_sync_runs r
CROSS JOIN LATERAL jsonb_array_elements(r.failures)
    WITH ORDINALITY AS item(value, ordinality)
ON CONFLICT DO NOTHING;

INSERT INTO public.release_sync_run_failures (
    run_id,
    kind,
    ordinal,
    user_id,
    message,
    occurred_at
)
SELECT
    r.id,
    'user',
    item.ordinality::integer,
    (item.value->>'user_id')::integer,
    item.value->>'error',
    r.finished_at
FROM public.release_sync_runs r
CROSS JOIN LATERAL jsonb_array_elements(r.user_failures)
    WITH ORDINALITY AS item(value, ordinality)
ON CONFLICT DO NOTHING;
