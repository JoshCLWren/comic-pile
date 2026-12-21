-- #7639 Undo snapshots 1/2: typed tables for `snapshots.thread_states` and
-- `snapshots.session_state`, and the copy of both JSON columns into them.
--
-- Additive only (owner rule): this file creates tables, indexes and
-- functions, and copies data. It drops nothing and does not change or delete
-- existing rows. The JSON columns stay until the separate drop step (#7656).
--
-- Writers (`issue_service.rs` insert_rating_snapshot and `issue_mutation.rs`
-- insert_edit_undo_snapshot) keep writing the JSON columns. A trigger copies
-- every insert into the typed tables, so both writers dual-write with no app
-- change and an app rollback is safe. The one reader (`undo_apply.rs`
-- SNAPSHOT_SQL) reads the documents that `snapshot_thread_states_json` and
-- `snapshot_session_state_json` rebuild from the typed tables.
--
-- Restore acts on key presence as well as values (`last_rating`,
-- `last_activity_at`, `catalog_issue_id` with a JSON null, an empty
-- `issue_changes` array, a present `issue_states` key). So the typed tables
-- keep presence: list and change-map flags, and `snapshot_state_extras` rows
-- for JSON nulls. Each typed value must have the JSON type restore reads
-- (a string for text and times, a number for numbers, a boolean for flags).
--
-- `snapshot_state_extras.reason`:
--   - `null`: the key was present with a JSON null.
--   - `dangling`: a value names a thread, issue or user that no longer
--     exists. The value is kept here because a foreign key cannot hold it.
--   - `unparsed`: an unknown key, or a value of the wrong JSON type. The
--     trigger keeps it here so a user's write never fails. The backfill is
--     strict: it RAISEs with a per-key count, so no deploy loses data.
--
-- Issue preimage ids (`issue_id`, `next_unread_issue_id`, `catalog_issue_id`)
-- have no foreign key on purpose: undo recreates issues that were deleted
-- after the snapshot and then points the thread at them again, so the
-- preimage must outlive the issue. `pending_thread_id` and
-- `pending_issue_id` are not read by restore, so they get real foreign keys
-- that clear on delete. Thread references cascade. A thread delete also
-- deletes its events, and `snapshots.event_id` cascades, so a rated thread's
-- snapshot goes with it. A cascaded queue or blocked change only drops an
-- update of a missing thread, which restore already skips.
--
-- `snapshot_state_extras.value` is `json`, not `jsonb`: `json` keeps the exact
-- text, so a number such as `1e2` reads back as the same JSON value.
--
-- Times are `timestamptz`. A time is typed only when its text names an
-- offset, so its instant does not depend on the session time zone. The
-- rebuilt text is the `timestamptz::text` form the writers use, and restore
-- casts it back with `::timestamptz`, so it reads the same instant.
--
-- This file holds the tables and the copy helpers. U1797824253 adds the
-- snapshot copy, the read functions, the trigger and the backfill.

CREATE TABLE public.snapshot_sessions (
    snapshot_id INTEGER PRIMARY KEY
        REFERENCES public.snapshots (id) ON DELETE CASCADE,
    has_session_state BOOLEAN NOT NULL,
    thread_states_version INTEGER,
    has_queue_changes BOOLEAN NOT NULL DEFAULT FALSE,
    has_blocked_changes BOOLEAN NOT NULL DEFAULT FALSE,
    has_snoozed_thread_ids BOOLEAN NOT NULL DEFAULT FALSE,
    current_die INTEGER,
    start_die INTEGER,
    manual_die INTEGER,
    automatic_die INTEGER,
    pending_thread_id INTEGER REFERENCES public.threads (id) ON DELETE SET NULL,
    pending_issue_id INTEGER REFERENCES public.issues (id) ON DELETE SET NULL,
    pending_thread_updated_at TIMESTAMPTZ,
    ended_at TIMESTAMPTZ,
    bandwidth_version TEXT,
    bandwidth_updated_at TIMESTAMPTZ,
    bandwidth_confidence DOUBLE PRECISION,
    active_bandwidth TEXT,
    bandwidth_source TEXT,
    predicted_bandwidth TEXT
);
CREATE INDEX ix_snapshot_sessions_pending_thread_id
    ON public.snapshot_sessions (pending_thread_id);
CREATE INDEX ix_snapshot_sessions_pending_issue_id
    ON public.snapshot_sessions (pending_issue_id);

CREATE TABLE public.snapshot_snoozes (
    snapshot_id INTEGER NOT NULL REFERENCES public.snapshots (id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    thread_id INTEGER NOT NULL REFERENCES public.threads (id) ON DELETE CASCADE,
    PRIMARY KEY (snapshot_id, ordinal)
);
CREATE INDEX ix_snapshot_snoozes_thread_id ON public.snapshot_snoozes (thread_id);

CREATE TABLE public.snapshot_queue_changes (
    snapshot_id INTEGER NOT NULL REFERENCES public.snapshots (id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES public.threads (id) ON DELETE CASCADE,
    queue_position INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, thread_id)
);
CREATE INDEX ix_snapshot_queue_changes_thread_id ON public.snapshot_queue_changes (thread_id);

CREATE TABLE public.snapshot_blocked_changes (
    snapshot_id INTEGER NOT NULL REFERENCES public.snapshots (id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES public.threads (id) ON DELETE CASCADE,
    is_blocked BOOLEAN NOT NULL,
    PRIMARY KEY (snapshot_id, thread_id)
);
CREATE INDEX ix_snapshot_blocked_changes_thread_id ON public.snapshot_blocked_changes (thread_id);

CREATE TABLE public.snapshot_thread_states (
    snapshot_id INTEGER NOT NULL REFERENCES public.snapshots (id) ON DELETE CASCADE,
    thread_id INTEGER NOT NULL REFERENCES public.threads (id) ON DELETE CASCADE,
    has_issue_changes BOOLEAN NOT NULL DEFAULT FALSE,
    has_issue_states BOOLEAN NOT NULL DEFAULT FALSE,
    has_created_issues BOOLEAN NOT NULL DEFAULT FALSE,
    has_deleted_issues BOOLEAN NOT NULL DEFAULT FALSE,
    uses_issue_tracking BOOLEAN,
    issues_remaining INTEGER,
    total_issues INTEGER,
    reading_progress TEXT,
    status TEXT,
    next_unread_issue_id INTEGER,
    last_activity_at TIMESTAMPTZ,
    last_rating DOUBLE PRECISION,
    queue_position_is_manual BOOLEAN,
    queue_position INTEGER,
    is_blocked BOOLEAN,
    title TEXT,
    format TEXT,
    notes TEXT,
    user_id INTEGER REFERENCES public.users (id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ,
    is_test BOOLEAN,
    PRIMARY KEY (snapshot_id, thread_id)
);
CREATE INDEX ix_snapshot_thread_states_thread_id ON public.snapshot_thread_states (thread_id);
CREATE INDEX ix_snapshot_thread_states_user_id ON public.snapshot_thread_states (user_id);

-- One table for the four issue lists of a thread entry. `ordinal` keeps the
-- array order.
CREATE TABLE public.snapshot_issue_states (
    snapshot_id INTEGER NOT NULL,
    thread_id INTEGER NOT NULL,
    list_kind TEXT NOT NULL CHECK (list_kind IN
        ('issue_changes', 'issue_states', 'created_issues', 'deleted_issues')),
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    issue_id INTEGER,
    "number" TEXT,
    issue_number TEXT,
    issue_number_alias TEXT,
    status TEXT,
    read_at TIMESTAMPTZ,
    "position" INTEGER,
    catalog_issue_id BIGINT,
    PRIMARY KEY (snapshot_id, thread_id, list_kind, ordinal),
    FOREIGN KEY (snapshot_id, thread_id)
        REFERENCES public.snapshot_thread_states (snapshot_id, thread_id) ON DELETE CASCADE
);

CREATE TABLE public.snapshot_state_extras (
    snapshot_id INTEGER NOT NULL REFERENCES public.snapshots (id) ON DELETE CASCADE,
    document TEXT NOT NULL CHECK (document IN ('thread_states', 'session_state')),
    path TEXT[] NOT NULL,
    value JSON NOT NULL,
    reason TEXT NOT NULL CHECK (reason IN ('null', 'dangling', 'unparsed')),
    PRIMARY KEY (snapshot_id, document, path)
);


-- The column kind of a key, by where the key sits. NULL means unknown.
CREATE FUNCTION public.snapshot_state_key_kind(p_scope TEXT, p_key TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN p_scope = 'session' THEN CASE p_key
            WHEN 'current_die' THEN 'int' WHEN 'start_die' THEN 'int'
            WHEN 'manual_die' THEN 'int' WHEN 'automatic_die' THEN 'int'
            WHEN 'pending_thread_id' THEN 'int' WHEN 'pending_issue_id' THEN 'int'
            WHEN 'pending_thread_updated_at' THEN 'time' WHEN 'ended_at' THEN 'time'
            WHEN 'bandwidth_version' THEN 'text' WHEN 'bandwidth_updated_at' THEN 'time'
            WHEN 'bandwidth_confidence' THEN 'float' WHEN 'active_bandwidth' THEN 'text'
            WHEN 'bandwidth_source' THEN 'text' WHEN 'predicted_bandwidth' THEN 'text'
        END
        WHEN p_scope = 'thread' THEN CASE p_key
            WHEN 'uses_issue_tracking' THEN 'bool' WHEN 'issues_remaining' THEN 'int'
            WHEN 'total_issues' THEN 'int' WHEN 'reading_progress' THEN 'text'
            WHEN 'status' THEN 'text' WHEN 'next_unread_issue_id' THEN 'int'
            WHEN 'last_activity_at' THEN 'time' WHEN 'last_rating' THEN 'float'
            WHEN 'queue_position_is_manual' THEN 'bool' WHEN 'queue_position' THEN 'int'
            WHEN 'is_blocked' THEN 'bool' WHEN 'title' THEN 'text'
            WHEN 'format' THEN 'text' WHEN 'notes' THEN 'text'
            WHEN 'user_id' THEN 'int' WHEN 'created_at' THEN 'time'
            WHEN 'is_test' THEN 'bool'
        END
        WHEN p_scope = 'issue' THEN CASE p_key
            WHEN 'id' THEN 'int' WHEN 'number' THEN 'text'
            WHEN 'issue_number' THEN 'text' WHEN 'issue_number_alias' THEN 'text'
            WHEN 'status' THEN 'text' WHEN 'read_at' THEN 'time'
            WHEN 'position' THEN 'int' WHEN 'catalog_issue_id' THEN 'bigint'
        END
    END
$$;

-- The text of one JSON value when it has the JSON type that a kind needs,
-- else NULL. The text casts to the column type without loss.
CREATE FUNCTION public.snapshot_state_parse(p_kind TEXT, p_value JSON) RETURNS TEXT
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    value_type TEXT := json_typeof(p_value);
    raw TEXT := p_value #>> '{}';
BEGIN
    IF p_kind = 'text' AND value_type = 'string' THEN
        RETURN raw;
    ELSIF p_kind = 'int' AND value_type = 'number' AND raw ~ '^-?[0-9]{1,9}$' THEN
        RETURN raw;
    ELSIF p_kind = 'bigint' AND value_type = 'number' AND raw ~ '^-?[0-9]{1,18}$' THEN
        RETURN raw;
    ELSIF p_kind = 'bool' AND value_type = 'boolean' THEN
        RETURN raw;
    ELSIF p_kind = 'float' AND value_type = 'number' THEN
        BEGIN
            PERFORM raw::DOUBLE PRECISION;
            RETURN raw;
        EXCEPTION WHEN others THEN
            RETURN NULL;
        END;
    ELSIF p_kind = 'time' AND value_type = 'string'
        AND raw ~ '(Z|z|[+-][0-9]{2}(:?[0-9]{2})?)$' THEN
        BEGIN
            PERFORM raw::TIMESTAMPTZ;
            RETURN raw;
        EXCEPTION WHEN others THEN
            RETURN NULL;
        END;
    END IF;
    RETURN NULL;
END
$$;

CREATE FUNCTION public.snapshot_state_extra(
    p_snapshot_id INTEGER, p_document TEXT, p_path TEXT[], p_value JSON, p_reason TEXT
) RETURNS VOID
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO public.snapshot_state_extras (snapshot_id, document, path, value, reason)
    VALUES (p_snapshot_id, p_document, p_path, p_value,
            CASE WHEN p_reason IS NOT NULL THEN p_reason
                 WHEN json_typeof(p_value) = 'null' THEN 'null'
                 ELSE 'unparsed' END)
    ON CONFLICT (snapshot_id, document, path)
    DO UPDATE SET value = EXCLUDED.value, reason = EXCLUDED.reason;
END
$$;

-- The keys of one JSON object. A repeated key keeps its last value, as the
-- Rust JSON reader does.
CREATE FUNCTION public.snapshot_state_keys(p_object JSON)
RETURNS TABLE (key TEXT, value JSON)
LANGUAGE sql IMMUTABLE AS $$
    SELECT DISTINCT ON (e.key) e.key, e.value
    FROM json_each(p_object) WITH ORDINALITY AS e(key, value, ord)
    ORDER BY e.key, e.ord DESC
$$;

-- The typed values of one object: each known key with a value of the right
-- JSON type goes to the result. Every other key goes to the extras under
-- `p_path`. `p_skip` keys are handled by the caller.
CREATE FUNCTION public.snapshot_state_scalars(
    p_snapshot_id INTEGER, p_document TEXT, p_scope TEXT, p_path TEXT[], p_object JSON,
    p_skip TEXT[]
) RETURNS JSONB
LANGUAGE plpgsql AS $$
DECLARE
    entry RECORD;
    parsed TEXT;
    vals JSONB := '{}';
BEGIN
    FOR entry IN SELECT * FROM public.snapshot_state_keys(p_object) LOOP
        CONTINUE WHEN entry.key = ANY (p_skip);
        parsed := public.snapshot_state_parse(
            public.snapshot_state_key_kind(p_scope, entry.key), entry.value);
        IF parsed IS NULL THEN
            PERFORM public.snapshot_state_extra(
                p_snapshot_id, p_document, p_path || entry.key, entry.value, NULL);
        ELSE
            vals := vals || jsonb_build_object(entry.key, parsed);
        END IF;
    END LOOP;
    RETURN vals;
END
$$;

-- Moves a typed id that names a missing row from `p_vals` to the extras.
CREATE FUNCTION public.snapshot_state_check_ref(
    p_snapshot_id INTEGER, p_document TEXT, p_path TEXT[], p_vals JSONB, p_key TEXT,
    p_present BOOLEAN
) RETURNS JSONB
LANGUAGE plpgsql AS $$
BEGIN
    IF p_vals ? p_key AND NOT p_present THEN
        PERFORM public.snapshot_state_extra(
            p_snapshot_id, p_document, p_path || p_key, to_json((p_vals ->> p_key)::INTEGER),
            'dangling');
        RETURN p_vals - p_key;
    END IF;
    RETURN p_vals;
END
$$;

-- Copies one issue list (`issue_changes`, `issue_states`, `created_issues`
-- or `deleted_issues`) of one thread entry. The ordinal keeps array order.
CREATE FUNCTION public.snapshot_state_copy_issues(
    p_snapshot_id INTEGER, p_thread_key TEXT, p_list TEXT, p_value JSON
) RETURNS VOID
LANGUAGE plpgsql AS $$
DECLARE
    elem RECORD;
    vals JSONB;
    path TEXT[];
BEGIN
    FOR elem IN
        SELECT a.value, a.ord - 1 AS ordinal
        FROM json_array_elements(p_value) WITH ORDINALITY AS a(value, ord)
    LOOP
        path := ARRAY[p_thread_key, p_list, elem.ordinal::TEXT];
        IF json_typeof(elem.value) <> 'object' THEN
            PERFORM public.snapshot_state_extra(
                p_snapshot_id, 'thread_states', path, elem.value, NULL);
            CONTINUE;
        END IF;
        vals := public.snapshot_state_scalars(
            p_snapshot_id, 'thread_states', 'issue', path, elem.value, '{}');
        INSERT INTO public.snapshot_issue_states (
            snapshot_id, thread_id, list_kind, ordinal, issue_id, "number", issue_number,
            issue_number_alias, status, read_at, "position", catalog_issue_id)
        VALUES (
            p_snapshot_id, p_thread_key::INTEGER, p_list, elem.ordinal,
            (vals ->> 'id')::INTEGER, vals ->> 'number', vals ->> 'issue_number',
            vals ->> 'issue_number_alias', vals ->> 'status', (vals ->> 'read_at')::TIMESTAMPTZ,
            (vals ->> 'position')::INTEGER, (vals ->> 'catalog_issue_id')::BIGINT);
    END LOOP;
END
$$;

-- Copies one thread entry. The caller checks that the thread exists.
CREATE FUNCTION public.snapshot_state_copy_thread(
    p_snapshot_id INTEGER, p_thread_key TEXT, p_entry JSON
) RETURNS VOID
LANGUAGE plpgsql AS $$
DECLARE
    lists CONSTANT TEXT[] := ARRAY['issue_changes', 'issue_states', 'created_issues',
                                   'deleted_issues'];
    entry RECORD;
    vals JSONB;
    arrays JSONB := '{}';
BEGIN
    vals := public.snapshot_state_scalars(
        p_snapshot_id, 'thread_states', 'thread', ARRAY[p_thread_key], p_entry, lists);
    vals := public.snapshot_state_check_ref(
        p_snapshot_id, 'thread_states', ARRAY[p_thread_key], vals, 'user_id',
        EXISTS (SELECT 1 FROM public.users WHERE id = (vals ->> 'user_id')::INTEGER));
    FOR entry IN
        SELECT * FROM public.snapshot_state_keys(p_entry) AS k WHERE k.key = ANY (lists)
    LOOP
        IF json_typeof(entry.value) = 'array' THEN
            arrays := arrays || jsonb_build_object(entry.key, TRUE);
        ELSE
            PERFORM public.snapshot_state_extra(
                p_snapshot_id, 'thread_states', ARRAY[p_thread_key, entry.key], entry.value,
                NULL);
        END IF;
    END LOOP;

    INSERT INTO public.snapshot_thread_states (
        snapshot_id, thread_id, has_issue_changes, has_issue_states, has_created_issues,
        has_deleted_issues, uses_issue_tracking, issues_remaining, total_issues,
        reading_progress, status, next_unread_issue_id, last_activity_at, last_rating,
        queue_position_is_manual, queue_position, is_blocked, title, format, notes, user_id,
        created_at, is_test)
    VALUES (
        p_snapshot_id, p_thread_key::INTEGER, arrays ? 'issue_changes',
        arrays ? 'issue_states', arrays ? 'created_issues', arrays ? 'deleted_issues',
        (vals ->> 'uses_issue_tracking')::BOOLEAN, (vals ->> 'issues_remaining')::INTEGER,
        (vals ->> 'total_issues')::INTEGER, vals ->> 'reading_progress', vals ->> 'status',
        (vals ->> 'next_unread_issue_id')::INTEGER, (vals ->> 'last_activity_at')::TIMESTAMPTZ,
        (vals ->> 'last_rating')::DOUBLE PRECISION,
        (vals ->> 'queue_position_is_manual')::BOOLEAN, (vals ->> 'queue_position')::INTEGER,
        (vals ->> 'is_blocked')::BOOLEAN, vals ->> 'title', vals ->> 'format', vals ->> 'notes',
        (vals ->> 'user_id')::INTEGER, (vals ->> 'created_at')::TIMESTAMPTZ,
        (vals ->> 'is_test')::BOOLEAN);

    FOR entry IN
        SELECT * FROM public.snapshot_state_keys(p_entry) AS k
        WHERE k.key = ANY (lists) AND json_typeof(k.value) = 'array'
    LOOP
        PERFORM public.snapshot_state_copy_issues(
            p_snapshot_id, p_thread_key, entry.key, entry.value);
    END LOOP;
END
$$;
