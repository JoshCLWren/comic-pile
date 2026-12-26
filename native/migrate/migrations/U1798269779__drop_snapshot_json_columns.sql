-- #7656 Step 2: drop the retired undo snapshot JSON columns.
--
-- #7639 copied `snapshots.thread_states` and `snapshots.session_state` into
-- typed tables and moved every read to `snapshot_thread_states_json` and
-- `snapshot_session_state_json`. U1797961793 (#7656 step 1) stopped the
-- writers from filling the JSON columns. Both are live in production.
--
-- Guard (owner rule for every drop): before anything changes, compare each
-- stored document with the document that the typed tables rebuild. Values
-- are compared, not counts. The only allowed difference is the spelling of a
-- UTC time: the writers stored `2026-09-21T21:24:31.832240+00:00` and the
-- rebuild returns the `timestamptz::text` form `2026-09-21 21:24:31.83224+00`.
-- Both name the same instant, and undo casts the text with `::timestamptz`.
-- Any other difference, or a missing typed copy, stops this migration and
-- nothing is dropped. A read-only check of production on 2026-12-26 found
-- all 992 stored snapshots equal under this rule.
--
-- The dual-write trigger reads both columns, and PostgreSQL does not drop a
-- column that a trigger names. So this file drops that trigger and its
-- function before the columns. Nothing else changes.

SET LOCAL lock_timeout = '5s';

-- The helper exists only for this guard and is dropped below.
CREATE FUNCTION pg_temp.snapshot_drop_canonical(p_document JSON) RETURNS JSONB
LANGUAGE sql IMMUTABLE AS $$
    SELECT regexp_replace(
        regexp_replace(
            regexp_replace(
                p_document::jsonb::text,
                '"(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2}(\.\d+)?)\+00:00"',
                '"\1 \2+00"', 'g'),
            '(\d{2}:\d{2}:\d{2}\.\d*?)0+\+00"', '\1+00"', 'g'),
        '(\d{2}:\d{2}:\d{2})\.\+00"', '\1+00"', 'g')::jsonb
$$;

DO $$
DECLARE
    v_count BIGINT;
    v_first INTEGER;
BEGIN
    SELECT count(*), min(s.id) INTO v_count, v_first
    FROM public.snapshots s
    WHERE (s.thread_states IS NOT NULL OR s.session_state IS NOT NULL)
      AND NOT EXISTS (
          SELECT 1 FROM public.snapshot_sessions t WHERE t.snapshot_id = s.id);
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7656 drop refused: % snapshots have JSON and no typed copy (first id %)',
            v_count, v_first;
    END IF;

    SELECT count(*), min(s.id) INTO v_count, v_first
    FROM public.snapshots s
    WHERE s.thread_states IS NOT NULL
      AND pg_temp.snapshot_drop_canonical(s.thread_states)
          IS DISTINCT FROM pg_temp.snapshot_drop_canonical(
              public.snapshot_thread_states_json(s.id));
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7656 drop refused: % snapshots have thread_states that differ from the typed copy (first id %)',
            v_count, v_first;
    END IF;

    SELECT count(*), min(s.id) INTO v_count, v_first
    FROM public.snapshots s
    WHERE s.session_state IS NOT NULL
      AND pg_temp.snapshot_drop_canonical(s.session_state)
          IS DISTINCT FROM pg_temp.snapshot_drop_canonical(
              coalesce(public.snapshot_session_state_json(s.id), 'null'::json));
    IF v_count > 0 THEN
        RAISE EXCEPTION '#7656 drop refused: % snapshots have session_state that differs from the typed copy (first id %)',
            v_count, v_first;
    END IF;
END
$$;

DROP FUNCTION pg_temp.snapshot_drop_canonical(JSON);

DROP TRIGGER IF EXISTS tr_snapshots_state_tables ON public.snapshots;
DROP FUNCTION IF EXISTS public.snapshot_state_sync();

ALTER TABLE public.snapshots
    DROP COLUMN thread_states,
    DROP COLUMN session_state;
