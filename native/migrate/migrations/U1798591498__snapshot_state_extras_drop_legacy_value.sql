-- #8274 (part of #7590), second release: drop the legacy JSON value column
-- from snapshot_state_extras now that typed columns are live and reads/writes
-- use them. First release (U1798570681) added typed storage, dual-wrote, and
-- switched reads. This release removes the dual-write and the legacy column.
--
-- Guard: refuse to drop if any row is unmapped or cannot be rebuilt from typed
-- columns (no silent default/discard).

DO $$
DECLARE
    bad_count INTEGER;
BEGIN
    SELECT count(*) INTO bad_count
    FROM public.snapshot_state_extras
    WHERE value_kind IS NULL;
    IF bad_count > 0 THEN
        RAISE EXCEPTION 'snapshot_state_extras drop: % rows have no typed value_kind', bad_count;
    END IF;

    -- Rebuild every row; snapshot_state_value_json raises on unmapped kinds or
    -- malformed typed payloads, so this detects mismatches/lossy rows.
    PERFORM public.snapshot_state_value_json(
        value_kind, value_text, value_int, value_bigint, value_float8, value_bool
    )
    FROM public.snapshot_state_extras;
END
$$;

-- Stop dual-writing the legacy JSON column; keep the same signature so
-- snapshot_state_copy and other callers remain unchanged.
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
    DROP COLUMN IF EXISTS value;
