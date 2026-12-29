-- #8274 (part of #7590): convert snapshot_state_extras.value (JSON) into
-- typed columns for the keys actually stored. Additive first release:
-- add typed storage, copy existing values, and switch reads/writes to it.
-- The JSON column stays until the second release drops it after this path
-- is live and verified. A guard in the second release must detect unmapped
-- keys/values and mismatches rather than silently defaulting.
--
-- Surviving extras after the strict U1797824253 backfill are only 'null'
-- (a known key present with JSON null) and 'dangling' (a reference to a
-- thread/issue that no longer exists, or a dangling whole thread entry).
-- Future trigger writes may also store 'unparsed' values. All shapes must
-- round-trip without loss, including number text such as 1e2.

ALTER TABLE public.snapshot_state_extras
    ADD COLUMN IF NOT EXISTS value_kind TEXT,
    ADD COLUMN IF NOT EXISTS value_text TEXT,
    ADD COLUMN IF NOT EXISTS value_int INTEGER,
    ADD COLUMN IF NOT EXISTS value_bigint BIGINT,
    ADD COLUMN IF NOT EXISTS value_float8 DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS value_bool BOOLEAN;

-- Classify one JSON value into typed columns. Returns NULL when the value
-- cannot be represented (the caller must refuse it, never default).
CREATE OR REPLACE FUNCTION public.snapshot_state_value_parts(p_value JSON)
RETURNS TABLE (
    value_kind TEXT,
    value_text TEXT,
    value_int INTEGER,
    value_bigint BIGINT,
    value_float8 DOUBLE PRECISION,
    value_bool BOOLEAN
)
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    value_type TEXT := json_typeof(p_value);
    raw TEXT := p_value #>> '{}';
BEGIN
    IF value_type = 'null' THEN
        RETURN QUERY SELECT 'null'::TEXT, NULL::TEXT, NULL::INTEGER, NULL::BIGINT,
                            NULL::DOUBLE PRECISION, NULL::BOOLEAN;
    ELSIF value_type = 'string' THEN
        RETURN QUERY SELECT 'text'::TEXT, raw, NULL::INTEGER, NULL::BIGINT,
                            NULL::DOUBLE PRECISION, NULL::BOOLEAN;
    ELSIF value_type = 'boolean' THEN
        RETURN QUERY SELECT 'bool'::TEXT, NULL::TEXT, NULL::INTEGER, NULL::BIGINT,
                            NULL::DOUBLE PRECISION, (raw = 'true');
    ELSIF value_type = 'number' THEN
        IF raw ~ '^-?[0-9]{1,9}$' THEN
            RETURN QUERY SELECT 'int'::TEXT, raw, raw::INTEGER, NULL::BIGINT,
                                NULL::DOUBLE PRECISION, NULL::BOOLEAN;
        ELSIF raw ~ '^-?[0-9]{1,18}$' THEN
            RETURN QUERY SELECT 'bigint'::TEXT, raw, NULL::INTEGER, raw::BIGINT,
                                NULL::DOUBLE PRECISION, NULL::BOOLEAN;
        ELSE
            BEGIN
                RETURN QUERY SELECT 'number'::TEXT, raw, NULL::INTEGER, NULL::BIGINT,
                                    raw::DOUBLE PRECISION, NULL::BOOLEAN;
            EXCEPTION WHEN others THEN
                -- Keep the original text; refuse lossy numeric coercion.
                RETURN QUERY SELECT 'number'::TEXT, raw, NULL::INTEGER, NULL::BIGINT,
                                    NULL::DOUBLE PRECISION, NULL::BOOLEAN;
            END;
        END IF;
    ELSIF value_type IN ('object', 'array') THEN
        -- Stored as canonical JSON text (not a json/jsonb column). Round-trips
        -- through the read functions which cast back to json.
        RETURN QUERY SELECT value_type, p_value::TEXT, NULL::INTEGER, NULL::BIGINT,
                            NULL::DOUBLE PRECISION, NULL::BOOLEAN;
    END IF;
    -- Unknown json_typeof: no row returned, caller must refuse.
END
$$;

-- Rebuild one JSON value from typed columns. Refuses unmapped kinds and
-- malformed payloads so a bad row cannot silently become NULL/empty.
CREATE OR REPLACE FUNCTION public.snapshot_state_value_json(
    p_kind TEXT,
    p_text TEXT,
    p_int INTEGER,
    p_bigint BIGINT,
    p_float8 DOUBLE PRECISION,
    p_bool BOOLEAN
) RETURNS JSON
LANGUAGE plpgsql IMMUTABLE AS $$
BEGIN
    CASE p_kind
        WHEN 'null' THEN RETURN 'null'::JSON;
        WHEN 'text' THEN
            IF p_text IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras text value missing text';
            END IF;
            RETURN to_json(p_text);
        WHEN 'bool' THEN
            IF p_bool IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras bool value missing payload';
            END IF;
            RETURN to_json(p_bool);
        WHEN 'int' THEN
            IF p_text IS NOT NULL THEN
                RETURN p_text::JSON; -- preserve original number text
            END IF;
            IF p_int IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras int value missing payload';
            END IF;
            RETURN to_json(p_int);
        WHEN 'bigint' THEN
            IF p_text IS NOT NULL THEN
                RETURN p_text::JSON;
            END IF;
            IF p_bigint IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras bigint value missing payload';
            END IF;
            RETURN to_json(p_bigint);
        WHEN 'number' THEN
            IF p_text IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras number value missing text';
            END IF;
            RETURN p_text::JSON;
        WHEN 'object', 'array' THEN
            IF p_text IS NULL THEN
                RAISE EXCEPTION 'snapshot_state_extras % value missing text', p_kind;
            END IF;
            RETURN p_text::JSON;
        ELSE
            RAISE EXCEPTION 'snapshot_state_extras unmapped value_kind: %', p_kind;
    END CASE;
END
$$;

-- Dual-write: populate typed columns and keep the legacy JSON column.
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
        snapshot_id, document, path, value, reason,
        value_kind, value_text, value_int, value_bigint, value_float8, value_bool
    )
    VALUES (
        p_snapshot_id, p_document, p_path, p_value, v_reason,
        v_kind, v_text, v_int, v_bigint, v_float8, v_bool
    )
    ON CONFLICT (snapshot_id, document, path)
    DO UPDATE SET
        value = EXCLUDED.value,
        reason = EXCLUDED.reason,
        value_kind = EXCLUDED.value_kind,
        value_text = EXCLUDED.value_text,
        value_int = EXCLUDED.value_int,
        value_bigint = EXCLUDED.value_bigint,
        value_float8 = EXCLUDED.value_float8,
        value_bool = EXCLUDED.value_bool;
END
$$;

-- Backfill typed columns from the legacy JSON value.
DO $$
DECLARE
    bad_count INTEGER;
BEGIN
    UPDATE public.snapshot_state_extras AS e
    SET (value_kind, value_text, value_int, value_bigint, value_float8, value_bool)
      = (SELECT p.value_kind, p.value_text, p.value_int, p.value_bigint, p.value_float8, p.value_bool
         FROM public.snapshot_state_value_parts(e.value) AS p)
    WHERE e.value_kind IS NULL;

    SELECT count(*) INTO bad_count
    FROM public.snapshot_state_extras
    WHERE value_kind IS NULL;
    IF bad_count > 0 THEN
        RAISE EXCEPTION 'snapshot_state_extras backfill: % rows could not be mapped to typed values', bad_count;
    END IF;
END
$$;

ALTER TABLE public.snapshot_state_extras
    ALTER COLUMN value_kind SET NOT NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'snapshot_state_extras_value_kind_check'
    ) THEN
        ALTER TABLE public.snapshot_state_extras
            ADD CONSTRAINT snapshot_state_extras_value_kind_check
            CHECK (value_kind IN ('null', 'text', 'bool', 'int', 'bigint', 'number', 'object', 'array'));
    END IF;
END
$$;

-- Keep JSON column for the first release (compatibility). New writes still
-- populate it; reads use typed columns. Second release drops it.
ALTER TABLE public.snapshot_state_extras
    ALTER COLUMN value DROP NOT NULL;

COMMENT ON COLUMN public.snapshot_state_extras.value IS
    'legacy: #8274 first release keeps dual-written JSON until typed path is live; second release drops this column';

-- Read path: rebuild JSON from typed columns (not the legacy JSON column).

CREATE OR REPLACE FUNCTION public.snapshot_issue_entry_json(
    p_snapshot_id INTEGER, p_thread_key TEXT, p_list TEXT, p_ordinal INTEGER
) RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    whole JSON;
BEGIN
    SELECT public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                            e.value_bigint, e.value_float8, e.value_bool)
    INTO whole
    FROM public.snapshot_state_extras AS e
    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
      AND e.path = ARRAY[p_thread_key, p_list, p_ordinal::TEXT];
    IF FOUND THEN
        RETURN whole;
    END IF;
    RETURN (
        SELECT COALESCE(json_object_agg(p.k, p.v ORDER BY p.k), '{}'::JSON)
        FROM (
            SELECT v.k, v.v
            FROM public.snapshot_issue_states AS i
            CROSS JOIN LATERAL (VALUES
                ('id', to_json(i.issue_id)), ('number', to_json(i."number")),
                ('issue_number', to_json(i.issue_number)),
                ('issue_number_alias', to_json(i.issue_number_alias)),
                ('status', to_json(i.status)), ('read_at', to_json(i.read_at::TEXT)),
                ('position', to_json(i."position")),
                ('catalog_issue_id', to_json(i.catalog_issue_id))
            ) AS v(k, v)
            WHERE i.snapshot_id = p_snapshot_id AND i.thread_id = p_thread_key::INTEGER
              AND i.list_kind = p_list AND i.ordinal = p_ordinal AND v.v IS NOT NULL
            UNION ALL
            SELECT e.path[4],
                   public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                    e.value_bigint, e.value_float8, e.value_bool)
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 4
              AND e.path[1:3] = ARRAY[p_thread_key, p_list, p_ordinal::TEXT]
        ) AS p
    );
END
$$;

CREATE OR REPLACE FUNCTION public.snapshot_thread_entry_json(p_snapshot_id INTEGER, p_thread_id INTEGER)
RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    thread_key CONSTANT TEXT := p_thread_id::TEXT;
BEGIN
    RETURN (
        SELECT COALESCE(json_object_agg(p.k, p.v ORDER BY p.k), '{}'::JSON)
        FROM (
            SELECT v.k, v.v
            FROM public.snapshot_thread_states AS t
            CROSS JOIN LATERAL (VALUES
                ('uses_issue_tracking', to_json(t.uses_issue_tracking)),
                ('issues_remaining', to_json(t.issues_remaining)),
                ('total_issues', to_json(t.total_issues)),
                ('reading_progress', to_json(t.reading_progress)),
                ('status', to_json(t.status)),
                ('next_unread_issue_id', to_json(t.next_unread_issue_id)),
                ('last_activity_at', to_json(t.last_activity_at::TEXT)),
                ('last_rating', to_json(t.last_rating)),
                ('queue_position_is_manual', to_json(t.queue_position_is_manual)),
                ('queue_position', to_json(t.queue_position)),
                ('is_blocked', to_json(t.is_blocked)), ('title', to_json(t.title)),
                ('format', to_json(t.format)), ('notes', to_json(t.notes)),
                ('user_id', to_json(t.user_id)), ('created_at', to_json(t.created_at::TEXT)),
                ('is_test', to_json(t.is_test))
            ) AS v(k, v)
            WHERE t.snapshot_id = p_snapshot_id AND t.thread_id = p_thread_id
              AND v.v IS NOT NULL
            UNION ALL
            SELECT l.kind, (
                SELECT COALESCE(
                    json_agg(public.snapshot_issue_entry_json(
                        p_snapshot_id, thread_key, l.kind, o.ordinal) ORDER BY o.ordinal),
                    '[]'::JSON)
                FROM (
                    SELECT i.ordinal FROM public.snapshot_issue_states AS i
                    WHERE i.snapshot_id = p_snapshot_id AND i.thread_id = p_thread_id
                      AND i.list_kind = l.kind
                    UNION
                    SELECT e.path[3]::INTEGER FROM public.snapshot_state_extras AS e
                    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
                      AND array_length(e.path, 1) = 3
                      AND e.path[1:2] = ARRAY[thread_key, l.kind]
                ) AS o)
            FROM public.snapshot_thread_states AS t
            CROSS JOIN LATERAL (VALUES
                ('issue_changes', t.has_issue_changes), ('issue_states', t.has_issue_states),
                ('created_issues', t.has_created_issues),
                ('deleted_issues', t.has_deleted_issues)
            ) AS l(kind, present)
            WHERE t.snapshot_id = p_snapshot_id AND t.thread_id = p_thread_id AND l.present
            UNION ALL
            SELECT e.path[2],
                   public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                    e.value_bigint, e.value_float8, e.value_bool)
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 2 AND e.path[1] = thread_key
        ) AS p
    );
END
$$;

CREATE OR REPLACE FUNCTION public.snapshot_thread_states_json(p_snapshot_id INTEGER) RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    whole JSON;
BEGIN
    SELECT public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                            e.value_bigint, e.value_float8, e.value_bool)
    INTO whole
    FROM public.snapshot_state_extras AS e
    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states' AND e.path = '{}';
    IF FOUND THEN
        RETURN whole;
    END IF;
    RETURN (
        SELECT COALESCE(json_object_agg(p.k, p.v ORDER BY p.k), '{}'::JSON)
        FROM (
            SELECT '_version' AS k, to_json(s.thread_states_version) AS v
            FROM public.snapshot_sessions AS s
            WHERE s.snapshot_id = p_snapshot_id AND s.thread_states_version IS NOT NULL
            UNION ALL
            SELECT c.kind, (
                SELECT COALESCE(json_object_agg(x.k, x.v ORDER BY x.k), '{}'::JSON)
                FROM (
                    SELECT q.thread_id::TEXT, to_json(q.queue_position)
                    FROM public.snapshot_queue_changes AS q
                    WHERE c.kind = '_queue_changes' AND q.snapshot_id = p_snapshot_id
                    UNION ALL
                    SELECT b.thread_id::TEXT, to_json(b.is_blocked)
                    FROM public.snapshot_blocked_changes AS b
                    WHERE c.kind = '_blocked_changes' AND b.snapshot_id = p_snapshot_id
                    UNION ALL
                    SELECT e.path[2],
                           public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                            e.value_bigint, e.value_float8, e.value_bool)
                    FROM public.snapshot_state_extras AS e
                    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
                      AND array_length(e.path, 1) = 2 AND e.path[1] = c.kind
                ) AS x(k, v))
            FROM public.snapshot_sessions AS s
            CROSS JOIN LATERAL (VALUES
                ('_queue_changes', s.has_queue_changes),
                ('_blocked_changes', s.has_blocked_changes)
            ) AS c(kind, present)
            WHERE s.snapshot_id = p_snapshot_id AND c.present
            UNION ALL
            SELECT t.thread_id::TEXT, public.snapshot_thread_entry_json(p_snapshot_id, t.thread_id)
            FROM public.snapshot_thread_states AS t
            WHERE t.snapshot_id = p_snapshot_id
            UNION ALL
            SELECT e.path[1],
                   public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                    e.value_bigint, e.value_float8, e.value_bool)
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 1
        ) AS p
    );
END
$$;

CREATE OR REPLACE FUNCTION public.snapshot_session_state_json(p_snapshot_id INTEGER) RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    whole JSON;
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.snapshot_sessions AS s
        WHERE s.snapshot_id = p_snapshot_id AND s.has_session_state
    ) THEN
        RETURN NULL;
    END IF;
    SELECT public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                            e.value_bigint, e.value_float8, e.value_bool)
    INTO whole
    FROM public.snapshot_state_extras AS e
    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'session_state' AND e.path = '{}';
    IF FOUND THEN
        RETURN whole;
    END IF;
    RETURN (
        SELECT COALESCE(json_object_agg(p.k, p.v ORDER BY p.k), '{}'::JSON)
        FROM (
            SELECT v.k, v.v
            FROM public.snapshot_sessions AS s
            CROSS JOIN LATERAL (VALUES
                ('current_die', to_json(s.current_die)), ('start_die', to_json(s.start_die)),
                ('manual_die', to_json(s.manual_die)),
                ('automatic_die', to_json(s.automatic_die)),
                ('pending_thread_id', to_json(s.pending_thread_id)),
                ('pending_issue_id', to_json(s.pending_issue_id)),
                ('pending_thread_updated_at', to_json(s.pending_thread_updated_at::TEXT)),
                ('ended_at', to_json(s.ended_at::TEXT)),
                ('bandwidth_version', to_json(s.bandwidth_version)),
                ('bandwidth_updated_at', to_json(s.bandwidth_updated_at::TEXT)),
                ('bandwidth_confidence', to_json(s.bandwidth_confidence)),
                ('active_bandwidth', to_json(s.active_bandwidth)),
                ('bandwidth_source', to_json(s.bandwidth_source)),
                ('predicted_bandwidth', to_json(s.predicted_bandwidth))
            ) AS v(k, v)
            WHERE s.snapshot_id = p_snapshot_id AND v.v IS NOT NULL
            UNION ALL
            SELECT 'snoozed_thread_ids', (
                SELECT COALESCE(json_agg(o.v ORDER BY o.ordinal), '[]'::JSON)
                FROM (
                    SELECT z.ordinal, to_json(z.thread_id) AS v
                    FROM public.snapshot_snoozes AS z WHERE z.snapshot_id = p_snapshot_id
                    UNION ALL
                    SELECT e.path[2]::INTEGER,
                           public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                            e.value_bigint, e.value_float8, e.value_bool)
                    FROM public.snapshot_state_extras AS e
                    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'session_state'
                      AND array_length(e.path, 1) = 2 AND e.path[1] = 'snoozed_thread_ids'
                ) AS o)
            FROM public.snapshot_sessions AS s
            WHERE s.snapshot_id = p_snapshot_id AND s.has_snoozed_thread_ids
            UNION ALL
            SELECT e.path[1],
                   public.snapshot_state_value_json(e.value_kind, e.value_text, e.value_int,
                                                    e.value_bigint, e.value_float8, e.value_bool)
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'session_state'
              AND array_length(e.path, 1) = 1
        ) AS p
    );
END
$$;
