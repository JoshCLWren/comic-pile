-- #8274 (part of #7590): drop the legacy snapshot_state_extras.value JSON
-- column once the typed path is live and verified. Second release: the
-- first release (U1798570681) added typed value columns, backfilled them
-- and switched snapshot extras reads/writes to them while keeping this
-- JSON column. This release removes it after a guard proves every stored
-- JSON value is represented by its typed copy, so nothing is silently
-- defaulted or discarded. Closure of #8274 requires this drop.

SET LOCAL lock_timeout = '5s';

-- Guard: refuse to drop while any row lacks a typed copy, or while any
-- typed copy rebuilds differently from the stored JSON. value_kind is NOT
-- NULL and CHECK-constrained to the mapped kinds, and
-- snapshot_state_value_json raises on an unmapped kind or a missing
-- payload, so both failure modes surface here instead of being defaulted.
DO $$
DECLARE
    v_count BIGINT;
    v_first INTEGER;
BEGIN
    SELECT count(*), min(snapshot_id) INTO v_count, v_first
    FROM public.snapshot_state_extras
    WHERE value_kind IS NULL;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#8274 drop refused: % extras rows lack a typed copy (first snapshot id %)',
            v_count, v_first;
    END IF;

    SELECT count(*), min(snapshot_id) INTO v_count, v_first
    FROM public.snapshot_state_extras
    WHERE public.snapshot_state_value_json(value_kind, value_text, value_int, value_bigint, value_float8, value_bool)::text
        IS DISTINCT FROM value::text;
    IF v_count > 0 THEN
        RAISE EXCEPTION '#8274 drop refused: % extras rows rebuild differently from the stored JSON (first snapshot id %)',
            v_count, v_first;
    END IF;
END
$$;

-- The dual-write trigger and sync function were already removed with the
-- snapshots JSON columns (U1798269779). snapshot_state_extra still names
-- this column, so replace it first, then drop the column.
CREATE OR REPLACE FUNCTION public.snapshot_state_extra(
    p_snapshot_id INTEGER, p_document TEXT, p_path TEXT[], p_value JSON, p_reason TEXT
) RETURNS VOID
LANGUAGE plpgsql AS $$
DECLARE
    v_kind TEXT;
    v_text TEXT;
    v_int INTEGER;
    v_bigint BIGINT;
    v_float8 DOUBLE PRECISION;
    v_bool BOOLEAN;
    v_reason TEXT;
BEGIN
    v_reason := CASE
        WHEN p_reason IS NOT NULL THEN p_reason
        WHEN json_typeof(p_value) = 'null' THEN 'null'
        ELSE 'unparsed'
    END;

    SELECT p.value_kind, p.value_text, p.value_int, p.value_bigint, p.value_float8, p.value_bool
    INTO v_kind, v_text, v_int, v_bigint, v_float8, v_bool
    FROM public.snapshot_state_value_parts(p_value) AS p;

    IF v_kind IS NULL THEN
        RAISE EXCEPTION 'snapshot_state_extras: unsupported JSON value type % at %/%',
            json_typeof(p_value), p_document, p_path;
    END IF;

    INSERT INTO public.snapshot_state_extras (
        snapshot_id, document, path, reason,
        value_kind, value_text, value_int, value_bigint, value_float8, value_bool
    )
    VALUES (
        p_snapshot_id, p_document, p_path, v_reason,
        v_kind, v_text, v_int, v_bigint, v_float8, v_bool
    )
    ON CONFLICT (snapshot_id, document, path)
    DO UPDATE SET
        reason = EXCLUDED.reason,
        value_kind = EXCLUDED.value_kind,
        value_text = EXCLUDED.value_text,
        value_int = EXCLUDED.value_int,
        value_bigint = EXCLUDED.value_bigint,
        value_float8 = EXCLUDED.value_float8,
        value_bool = EXCLUDED.value_bool;
END
$$;

ALTER TABLE public.snapshot_state_extras
    DROP COLUMN value;
