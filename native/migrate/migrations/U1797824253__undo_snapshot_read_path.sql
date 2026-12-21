-- #7639 Undo snapshots 2/2: copy, read path, dual-write trigger and backfill
-- for the typed snapshot tables that U1797824252 creates. See that file for
-- the table design and the meaning of `snapshot_state_extras`.
--
-- Additive only (owner rule): this file creates functions and a trigger and
-- copies data. It drops nothing and does not change or delete existing rows.

-- Copies the two JSON documents of one snapshot into the typed tables.
CREATE FUNCTION public.snapshot_state_copy(
    p_snapshot_id INTEGER, p_thread_states JSON, p_session_state JSON
) RETURNS VOID
LANGUAGE plpgsql AS $$
DECLARE
    canonical_id CONSTANT TEXT := '^[1-9][0-9]{0,8}$';
    entry RECORD;
    change RECORD;
    svals JSONB := '{}';
    version TEXT;
    parsed TEXT;
    has_queue BOOLEAN := FALSE;
    has_blocked BOOLEAN := FALSE;
    has_snoozes BOOLEAN := FALSE;
BEGIN
    IF p_session_state IS NOT NULL AND json_typeof(p_session_state) <> 'object' THEN
        PERFORM public.snapshot_state_extra(
            p_snapshot_id, 'session_state', '{}', p_session_state, NULL);
    ELSIF p_session_state IS NOT NULL THEN
        svals := public.snapshot_state_scalars(
            p_snapshot_id, 'session_state', 'session', '{}', p_session_state,
            ARRAY['snoozed_thread_ids']);
        svals := public.snapshot_state_check_ref(
            p_snapshot_id, 'session_state', '{}', svals, 'pending_thread_id',
            EXISTS (SELECT 1 FROM public.threads
                    WHERE id = (svals ->> 'pending_thread_id')::INTEGER));
        svals := public.snapshot_state_check_ref(
            p_snapshot_id, 'session_state', '{}', svals, 'pending_issue_id',
            EXISTS (SELECT 1 FROM public.issues
                    WHERE id = (svals ->> 'pending_issue_id')::INTEGER));
        FOR entry IN
            SELECT * FROM public.snapshot_state_keys(p_session_state) AS k
            WHERE k.key = 'snoozed_thread_ids'
        LOOP
            IF json_typeof(entry.value) <> 'array' THEN
                PERFORM public.snapshot_state_extra(
                    p_snapshot_id, 'session_state', ARRAY[entry.key], entry.value, NULL);
                CONTINUE;
            END IF;
            has_snoozes := TRUE;
            FOR change IN
                SELECT a.value, a.ord - 1 AS ordinal
                FROM json_array_elements(entry.value) WITH ORDINALITY AS a(value, ord)
            LOOP
                parsed := public.snapshot_state_parse('int', change.value);
                IF parsed IS NULL THEN
                    PERFORM public.snapshot_state_extra(
                        p_snapshot_id, 'session_state',
                        ARRAY[entry.key, change.ordinal::TEXT], change.value, NULL);
                ELSIF NOT EXISTS (SELECT 1 FROM public.threads WHERE id = parsed::INTEGER) THEN
                    PERFORM public.snapshot_state_extra(
                        p_snapshot_id, 'session_state',
                        ARRAY[entry.key, change.ordinal::TEXT], change.value, 'dangling');
                ELSE
                    INSERT INTO public.snapshot_snoozes (snapshot_id, ordinal, thread_id)
                    VALUES (p_snapshot_id, change.ordinal, parsed::INTEGER);
                END IF;
            END LOOP;
        END LOOP;
    END IF;

    IF p_thread_states IS NOT NULL AND json_typeof(p_thread_states) <> 'object' THEN
        PERFORM public.snapshot_state_extra(
            p_snapshot_id, 'thread_states', '{}', p_thread_states, NULL);
    ELSIF p_thread_states IS NOT NULL THEN
        FOR entry IN SELECT * FROM public.snapshot_state_keys(p_thread_states) LOOP
            IF entry.key = '_version' THEN
                version := public.snapshot_state_parse('int', entry.value);
                IF version IS NULL THEN
                    PERFORM public.snapshot_state_extra(
                        p_snapshot_id, 'thread_states', ARRAY[entry.key], entry.value, NULL);
                END IF;
            ELSIF entry.key IN ('_queue_changes', '_blocked_changes')
                AND json_typeof(entry.value) = 'object' THEN
                IF entry.key = '_queue_changes' THEN
                    has_queue := TRUE;
                ELSE
                    has_blocked := TRUE;
                END IF;
                FOR change IN SELECT * FROM public.snapshot_state_keys(entry.value) LOOP
                    parsed := public.snapshot_state_parse(
                        CASE entry.key WHEN '_queue_changes' THEN 'int' ELSE 'bool' END,
                        change.value);
                    IF parsed IS NULL OR change.key !~ canonical_id THEN
                        PERFORM public.snapshot_state_extra(
                            p_snapshot_id, 'thread_states', ARRAY[entry.key, change.key],
                            change.value, NULL);
                    ELSIF NOT EXISTS (
                        SELECT 1 FROM public.threads WHERE id = change.key::INTEGER
                    ) THEN
                        PERFORM public.snapshot_state_extra(
                            p_snapshot_id, 'thread_states', ARRAY[entry.key, change.key],
                            change.value, 'dangling');
                    ELSIF entry.key = '_queue_changes' THEN
                        INSERT INTO public.snapshot_queue_changes
                            (snapshot_id, thread_id, queue_position)
                        VALUES (p_snapshot_id, change.key::INTEGER, parsed::INTEGER);
                    ELSE
                        INSERT INTO public.snapshot_blocked_changes
                            (snapshot_id, thread_id, is_blocked)
                        VALUES (p_snapshot_id, change.key::INTEGER, parsed::BOOLEAN);
                    END IF;
                END LOOP;
            ELSIF entry.key ~ canonical_id AND json_typeof(entry.value) = 'object' THEN
                IF EXISTS (SELECT 1 FROM public.threads WHERE id = entry.key::INTEGER) THEN
                    PERFORM public.snapshot_state_copy_thread(
                        p_snapshot_id, entry.key, entry.value);
                ELSE
                    PERFORM public.snapshot_state_extra(
                        p_snapshot_id, 'thread_states', ARRAY[entry.key], entry.value,
                        'dangling');
                END IF;
            ELSE
                PERFORM public.snapshot_state_extra(
                    p_snapshot_id, 'thread_states', ARRAY[entry.key], entry.value, NULL);
            END IF;
        END LOOP;
    END IF;

    INSERT INTO public.snapshot_sessions (
        snapshot_id, has_session_state, thread_states_version, has_queue_changes,
        has_blocked_changes, has_snoozed_thread_ids, current_die, start_die, manual_die,
        automatic_die, pending_thread_id, pending_issue_id, pending_thread_updated_at, ended_at,
        bandwidth_version, bandwidth_updated_at, bandwidth_confidence, active_bandwidth,
        bandwidth_source, predicted_bandwidth)
    VALUES (
        p_snapshot_id, p_session_state IS NOT NULL, version::INTEGER, has_queue, has_blocked,
        has_snoozes, (svals ->> 'current_die')::INTEGER, (svals ->> 'start_die')::INTEGER,
        (svals ->> 'manual_die')::INTEGER, (svals ->> 'automatic_die')::INTEGER,
        (svals ->> 'pending_thread_id')::INTEGER, (svals ->> 'pending_issue_id')::INTEGER,
        (svals ->> 'pending_thread_updated_at')::TIMESTAMPTZ,
        (svals ->> 'ended_at')::TIMESTAMPTZ, svals ->> 'bandwidth_version',
        (svals ->> 'bandwidth_updated_at')::TIMESTAMPTZ,
        (svals ->> 'bandwidth_confidence')::DOUBLE PRECISION, svals ->> 'active_bandwidth',
        svals ->> 'bandwidth_source', svals ->> 'predicted_bandwidth');
END
$$;

-- One element of an issue list, rebuilt from the typed row and its extras.
CREATE FUNCTION public.snapshot_issue_entry_json(
    p_snapshot_id INTEGER, p_thread_key TEXT, p_list TEXT, p_ordinal INTEGER
) RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    whole JSON;
BEGIN
    SELECT e.value INTO whole FROM public.snapshot_state_extras AS e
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
            SELECT e.path[4], e.value
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 4
              AND e.path[1:3] = ARRAY[p_thread_key, p_list, p_ordinal::TEXT]
        ) AS p
    );
END
$$;

-- One thread entry, rebuilt from its typed row, its issue lists and extras.
CREATE FUNCTION public.snapshot_thread_entry_json(p_snapshot_id INTEGER, p_thread_id INTEGER)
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
            SELECT e.path[2], e.value
            FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 2 AND e.path[1] = thread_key
        ) AS p
    );
END
$$;

-- The `thread_states` document of one snapshot, rebuilt from the typed
-- tables. Undo reads this in place of the JSON column.
CREATE FUNCTION public.snapshot_thread_states_json(p_snapshot_id INTEGER) RETURNS JSON
LANGUAGE plpgsql STABLE AS $$
DECLARE
    whole JSON;
BEGIN
    SELECT e.value INTO whole FROM public.snapshot_state_extras AS e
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
                    SELECT e.path[2], e.value FROM public.snapshot_state_extras AS e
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
            SELECT e.path[1], e.value FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'thread_states'
              AND array_length(e.path, 1) = 1
        ) AS p
    );
END
$$;

-- The `session_state` document of one snapshot, or NULL when the snapshot
-- has none. Undo reads this in place of the JSON column.
CREATE FUNCTION public.snapshot_session_state_json(p_snapshot_id INTEGER) RETURNS JSON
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
    SELECT e.value INTO whole FROM public.snapshot_state_extras AS e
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
                    SELECT e.path[2]::INTEGER, e.value FROM public.snapshot_state_extras AS e
                    WHERE e.snapshot_id = p_snapshot_id AND e.document = 'session_state'
                      AND array_length(e.path, 1) = 2 AND e.path[1] = 'snoozed_thread_ids'
                ) AS o)
            FROM public.snapshot_sessions AS s
            WHERE s.snapshot_id = p_snapshot_id AND s.has_snoozed_thread_ids
            UNION ALL
            SELECT e.path[1], e.value FROM public.snapshot_state_extras AS e
            WHERE e.snapshot_id = p_snapshot_id AND e.document = 'session_state'
              AND array_length(e.path, 1) = 1
        ) AS p
    );
END
$$;

-- Dual write: every insert into `snapshots` also fills the typed tables, so
-- both Rust writers write both shapes with no code change. An update of a
-- JSON column (nothing does this today) replaces that snapshot's typed rows
-- so the two shapes cannot drift. The delete touches only the new tables.
CREATE FUNCTION public.snapshot_state_sync() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        DELETE FROM public.snapshot_sessions WHERE snapshot_id = NEW.id;
        DELETE FROM public.snapshot_snoozes WHERE snapshot_id = NEW.id;
        DELETE FROM public.snapshot_queue_changes WHERE snapshot_id = NEW.id;
        DELETE FROM public.snapshot_blocked_changes WHERE snapshot_id = NEW.id;
        DELETE FROM public.snapshot_thread_states WHERE snapshot_id = NEW.id;
        DELETE FROM public.snapshot_state_extras WHERE snapshot_id = NEW.id;
    END IF;
    PERFORM public.snapshot_state_copy(NEW.id, NEW.thread_states, NEW.session_state);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_snapshots_state_tables
AFTER INSERT OR UPDATE OF thread_states, session_state ON public.snapshots
FOR EACH ROW EXECUTE FUNCTION public.snapshot_state_sync();

-- Strict backfill. Each snapshot is copied once (a re-run skips rows that
-- already have a `snapshot_sessions` row). JSON nulls and references to
-- missing rows are kept as extras. Any other value that does not fit the
-- typed tables stops the migration with a count per key path, so a deploy
-- never loses data. A number in a path shows as `*`.
DO $$
DECLARE
    copied INTEGER;
    nulls INTEGER;
    dangling INTEGER;
    problems TEXT;
BEGIN
    PERFORM public.snapshot_state_copy(s.id, s.thread_states, s.session_state)
    FROM public.snapshots AS s
    WHERE NOT EXISTS (
        SELECT 1 FROM public.snapshot_sessions AS c WHERE c.snapshot_id = s.id
    )
    ORDER BY s.id;
    GET DIAGNOSTICS copied = ROW_COUNT;

    SELECT string_agg(format('%s %s: %s', x.document, x.label, x.n), '; '
                      ORDER BY x.document, x.label)
    INTO problems
    FROM (
        SELECT e.document,
               array_to_string(ARRAY(
                   SELECT CASE WHEN part ~ '^-?[0-9]+$' THEN '*' ELSE part END
                   FROM unnest(e.path) AS part), '.') AS label,
               count(*) AS n
        FROM public.snapshot_state_extras AS e
        WHERE e.reason = 'unparsed'
        GROUP BY 1, 2
    ) AS x;
    IF problems IS NOT NULL THEN
        RAISE EXCEPTION 'undo snapshot backfill: values do not fit the typed tables: %',
            problems;
    END IF;

    SELECT count(*) FILTER (WHERE reason = 'null'), count(*) FILTER (WHERE reason = 'dangling')
    INTO nulls, dangling
    FROM public.snapshot_state_extras;
    RAISE NOTICE 'undo snapshot backfill: % snapshots copied, % JSON nulls, % dangling values',
        copied, nulls, dangling;
END
$$;
