-- #7640 step 1 of 2: typed archive tables for reader_history_records.row_data.
--
-- Additive only (owner rule 2026-12-20): this file creates tables, indexes,
-- functions, triggers and a view, and copies existing archive rows into the
-- typed tables. It drops nothing, alters no existing column and never updates
-- or deletes an existing row. reader_history_records.row_data stays the
-- rollback copy until the drop issue (#7657) removes it.
--
-- Shape: one archive table per source type with typed columns that mirror the
-- live table at migration time:
--   issues                         -> reader_history_issues
--   threads                        -> reader_history_threads (+ child tables
--                                     for blocked_by_thread_ids,
--                                     blocked_by_issue_ids and the normalized
--                                     manual_creator_credits rows)
--   events                         -> reader_history_events_archive
--   issue_external_identity_mappings -> reader_history_issue_mappings
--   thread_external_series_mappings  -> reader_history_series_mappings
--   issue_metadata_corrections     -> reader_history_metadata_corrections
--   issue_read_operation_items     -> reader_history_read_operation_items
-- Every table has history_record_id (the only real foreign key: it points at
-- reader_history_records and cascades), reason and archived_at. Archived ids
-- that name deleted live rows stay plain columns, the V24 archive rule, and
-- carry the same legacy: #7598 marker as the existing journal id columns.
--
-- Backfill: every existing row must parse into the pinned shape. Rows whose
-- JSON does not parse are counted and the migration RAISEs before copying, so
-- nothing is silently lost. The copy is set-based and idempotent
-- (INSERT ... SELECT ... ON CONFLICT DO NOTHING), so a replay copies nothing
-- twice and never rewrites a row a trigger already wrote.
--
-- Dual write: archive_reader_history() still writes reader_history_records
-- (with row_data), then copies the same row into the typed archive table in
-- the same transaction. The typed copy is best-effort for the trigger so a
-- malformed old row never blocks a legitimate product delete; the backfill is
-- strict.
--
-- Reads: the reader_history_events view reads its payload columns and rebuilds
-- row_data from reader_history_events_archive, never from the legacy JSON.
-- Archive rows are insert-only: UPDATE and DELETE raise restrict_violation
-- unless the documented retention setting is on.

-- Value-shape checks shared by strict backfill validation and the trigger.
CREATE FUNCTION public.reader_history_value_ok(p_value jsonb, p_kind text)
RETURNS boolean
LANGUAGE plpgsql
IMMUTABLE
AS $$
DECLARE
    raw text;
    n numeric;
BEGIN
    IF p_value IS NULL OR jsonb_typeof(p_value) = 'null' THEN
        RETURN true;
    END IF;
    IF p_kind = 'json' THEN
        RETURN true;
    END IF;
    IF p_kind = 'string' THEN
        RETURN jsonb_typeof(p_value) = 'string';
    END IF;
    IF p_kind = 'bool' THEN
        RETURN jsonb_typeof(p_value) = 'boolean';
    END IF;
    IF p_kind IN ('int', 'bigint', 'float') THEN
        IF jsonb_typeof(p_value) <> 'number' THEN
            RETURN false;
        END IF;
        raw := p_value #>> '{}';
        IF p_kind IN ('int', 'bigint') AND raw !~ '^-?[0-9]+$' THEN
            RETURN false;
        END IF;
        BEGIN
            n := raw::numeric;
        EXCEPTION WHEN others THEN
            RETURN false;
        END;
        IF p_kind = 'int' THEN
            RETURN n BETWEEN -2147483648 AND 2147483647;
        END IF;
        IF p_kind = 'bigint' THEN
            RETURN n BETWEEN -9223372036854775808 AND 9223372036854775807;
        END IF;
        RETURN true;
    END IF;
    raw := p_value #>> '{}';
    IF p_kind = 'time' THEN
        IF jsonb_typeof(p_value) <> 'string' THEN
            RETURN false;
        END IF;
        BEGIN
            PERFORM raw::timestamptz;
        EXCEPTION WHEN others THEN
            RETURN false;
        END;
        RETURN true;
    END IF;
    IF p_kind = 'date' THEN
        IF jsonb_typeof(p_value) <> 'string' THEN
            RETURN false;
        END IF;
        BEGIN
            PERFORM raw::date;
        EXCEPTION WHEN others THEN
            RETURN false;
        END;
        RETURN true;
    END IF;
    IF p_kind = 'string_array' THEN
        IF jsonb_typeof(p_value) <> 'array' THEN
            RETURN false;
        END IF;
        RETURN NOT EXISTS (
            SELECT 1 FROM jsonb_array_elements(p_value) AS e
            WHERE jsonb_typeof(e) <> 'string'
        );
    END IF;
    IF p_kind = 'int_array' THEN
        IF jsonb_typeof(p_value) <> 'array' THEN
            RETURN false;
        END IF;
        RETURN NOT EXISTS (
            SELECT 1 FROM jsonb_array_elements(p_value) AS e
            WHERE NOT public.reader_history_value_ok(e, 'int')
        );
    END IF;
    IF p_kind = 'credits' THEN
        RETURN jsonb_typeof(p_value) = 'array';
    END IF;
    RETURN false;
END;
$$;

-- True when one archived JSON row matches the pinned shape of its source type.
CREATE FUNCTION public.reader_history_row_valid(p_source_table text, p_row jsonb)
RETURNS boolean
LANGUAGE plpgsql
IMMUTABLE
AS $$
DECLARE
    keys text[];
    kinds text[];
    k text;
    i integer;
BEGIN
    IF p_row IS NULL OR jsonb_typeof(p_row) <> 'object' THEN
        RETURN false;
    END IF;
    CASE p_source_table
        WHEN 'issues' THEN
            keys := ARRAY[
                'id', 'thread_id', 'issue_number', 'status', 'read_at',
                'created_at', 'position', 'catalog_issue_id',
                'merged_into_issue_id', 'merged_at', 'issue_number_alias',
                'global_issue_mapping_id', 'on_sale_date'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'time', 'time', 'int',
                'bigint', 'int', 'time', 'string', 'int', 'date'
            ];
        WHEN 'threads' THEN
            keys := ARRAY[
                'id', 'user_id', 'title', 'format', 'status', 'queue_position',
                'queue_position_is_manual', 'queue_order_key', 'is_blocked',
                'issues_remaining', 'publishing_run_complete', 'notes',
                'is_test', 'last_rating', 'last_activity_at',
                'catalog_series_id', 'global_series_mapping_id',
                'queue_exclusion_group_id', 'created_at', 'total_issues',
                'next_unread_issue_id', 'reading_progress',
                'blocked_by_thread_ids', 'blocked_by_issue_ids',
                'manual_creator_credits'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'string', 'int', 'bool',
                'bigint', 'bool', 'int', 'bool', 'string', 'bool', 'float',
                'time', 'bigint', 'int', 'int', 'time', 'int', 'int', 'string',
                'int_array', 'int_array', 'credits'
            ];
        WHEN 'events' THEN
            keys := ARRAY[
                'id', 'type', 'timestamp', 'die', 'result', 'selected_thread_id',
                'selection_method', 'rating', 'issues_read', 'queue_move',
                'die_after', 'thread_id', 'issue_id', 'issue_number',
                'recommendation_reason_codes', 'source_roll_event_id',
                'recommendation_context', 'context',
                'rolling_recommendation_context', 'user_id',
                'linked_roll_event_id', 'rating_dice_event_id',
                'dice_command_key', 'issue_command_key', 'roll_offer_key',
                'idempotency_key', 'event_source', 'undone_by_snapshot_id',
                'undo_of_issue_read_operation', 'session_id'
            ];
            kinds := ARRAY[
                'int', 'string', 'time', 'int', 'int', 'int', 'string',
                'float', 'int', 'string', 'int', 'int', 'int', 'string',
                'string_array', 'int', 'json', 'json', 'json', 'int', 'int',
                'int', 'string', 'string', 'string', 'string', 'string', 'int',
                'bigint', 'int'
            ];
        WHEN 'issue_external_identity_mappings' THEN
            keys := ARRAY[
                'id', 'issue_id', 'external_identity_id', 'status',
                'evidence_source', 'confidence', 'created_at', 'updated_at',
                'rejection_reason', 'evidence_json'
            ];
            kinds := ARRAY[
                'int', 'int', 'int', 'string', 'string', 'float', 'time',
                'time', 'string', 'json'
            ];
        WHEN 'thread_external_series_mappings' THEN
            keys := ARRAY[
                'id', 'thread_id', 'external_identity_id', 'status',
                'evidence_source', 'confidence', 'created_at', 'updated_at'
            ];
            kinds := ARRAY[
                'int', 'int', 'int', 'string', 'string', 'float', 'time', 'time'
            ];
        WHEN 'issue_metadata_corrections' THEN
            keys := ARRAY[
                'id', 'issue_id', 'field_name', 'provider_value',
                'canonical_value', 'provenance', 'created_by', 'reverted_at',
                'created_at', 'updated_at'
            ];
            kinds := ARRAY[
                'int', 'int', 'string', 'string', 'string', 'string', 'int',
                'time', 'time', 'time'
            ];
        WHEN 'issue_read_operation_items' THEN
            keys := ARRAY[
                'id', 'operation_id', 'issue_id', 'thread_id', 'issue_number',
                'previous_status', 'previous_read_at'
            ];
            kinds := ARRAY[
                'bigint', 'bigint', 'int', 'int', 'string', 'string', 'time'
            ];
        ELSE
            RETURN false;
    END CASE;

    FOR k IN SELECT jsonb_object_keys(p_row) LOOP
        IF NOT (k = ANY (keys)) THEN
            RETURN false;
        END IF;
    END LOOP;
    FOR i IN 1..cardinality(keys) LOOP
        IF p_row ? keys[i]
           AND NOT public.reader_history_value_ok(p_row -> keys[i], kinds[i]) THEN
            RETURN false;
        END IF;
    END LOOP;

    CASE p_source_table
        WHEN 'issues' THEN
            IF p_row ? 'status'
               AND (p_row ->> 'status') NOT IN ('read', 'unread') THEN
                RETURN false;
            END IF;
        WHEN 'threads' THEN
            IF p_row ? 'status'
               AND (p_row ->> 'status') NOT IN ('active', 'completed', 'excluded') THEN
                RETURN false;
            END IF;
        WHEN 'events' THEN
            IF p_row ? 'type' AND (p_row ->> 'type') NOT IN (
                'roll', 'rate', 'snooze', 'unsnooze', 'manual_die', 'reset_dice',
                'dismiss', 'undo', 'rolled_but_skipped', 'unskip', 'shuffle',
                'reorder', 'delete', 'issue_read', 'issue_unread',
                'issue_command', 'issue_deleted', 'issues_created',
                'session_mode', 'reading_mode', 'reading_graph_repair'
            ) THEN
                RETURN false;
            END IF;
        WHEN 'issue_external_identity_mappings', 'thread_external_series_mappings' THEN
            IF p_row ? 'status' AND (p_row ->> 'status') NOT IN (
                'unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'
            ) THEN
                RETURN false;
            END IF;
            IF p_row ? 'confidence' AND (p_row ->> 'confidence') IS NOT NULL
               AND ((p_row ->> 'confidence')::double precision < 0
                    OR (p_row ->> 'confidence')::double precision > 1) THEN
                RETURN false;
            END IF;
        WHEN 'issue_read_operation_items' THEN
            IF p_row ? 'previous_status'
               AND (p_row ->> 'previous_status') NOT IN ('read', 'unread') THEN
                RETURN false;
            END IF;
        ELSE
            NULL;
    END CASE;
    RETURN true;
END;
$$;

-- The credit parser this file owns. It is a copy of thread_manual_credits_parse
-- (U1797936400): #8149 drops that function together with the live column, and
-- the backfill and the archive writer must work before and after that drop.
CREATE FUNCTION public.reader_history_manual_credits_parse(p_credits json)
RETURNS TABLE (name text, role text, "position" integer)
LANGUAGE sql IMMUTABLE AS $$
    WITH doc AS (
        SELECT CASE WHEN jsonb_typeof(p_credits::jsonb) = 'array'
                    THEN p_credits::jsonb
                    ELSE '[]'::jsonb END AS credits
    ),
    valid_credits AS (
        SELECT c.ord AS credit_ord, c.value AS item
        FROM doc,
             jsonb_array_elements(doc.credits) WITH ORDINALITY AS c(value, ord)
        WHERE jsonb_typeof(c.value) = 'object'
          AND jsonb_typeof(c.value -> 'name') = 'string'
          AND btrim(c.value ->> 'name', E' \t\r\n') <> ''
    ),
    credit_roles AS (
        SELECT v.credit_ord, v.item, r.role_ord,
               btrim(r.role, E' \t\r\n') AS role
        FROM valid_credits v
        JOIN LATERAL (
            SELECT e.ord AS role_ord, e.value #>> '{}' AS role
            FROM jsonb_array_elements(
                     CASE WHEN jsonb_typeof(v.item -> 'roles') = 'array'
                          THEN v.item -> 'roles'
                          ELSE '[]'::jsonb END
                 ) WITH ORDINALITY AS e(value, ord)
            WHERE jsonb_typeof(e.value) = 'string'
            UNION ALL
            SELECT p.ord, p.value
            FROM unnest(string_to_array(v.item ->> 'roles', ','))
                 WITH ORDINALITY AS p(value, ord)
            WHERE jsonb_typeof(v.item -> 'roles') = 'string'
        ) r ON TRUE
        WHERE r.role IS NOT NULL
          AND btrim(r.role, E' \t\r\n') <> ''
    ),
    rows_in_order AS (
        SELECT cr.credit_ord, cr.item, cr.role_ord, cr.role
        FROM credit_roles cr
        UNION ALL
        SELECT v.credit_ord, v.item, 0, NULL::text
        FROM valid_credits v
        WHERE NOT EXISTS (
            SELECT 1 FROM credit_roles cr WHERE cr.credit_ord = v.credit_ord
        )
    )
    SELECT r.item ->> 'name' AS name,
           r.role,
           (row_number() OVER (ORDER BY r.credit_ord, r.role_ord))::integer - 1 AS "position"
    FROM rows_in_order r;
$$;

CREATE TABLE public.reader_history_issues (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    thread_id integer,
    issue_number character varying(50),
    status character varying(20),
    read_at timestamp with time zone,
    created_at timestamp with time zone,
    "position" integer,
    catalog_issue_id bigint,
    merged_into_issue_id integer,
    merged_at timestamp with time zone,
    issue_number_alias character varying(50),
    global_issue_mapping_id integer,
    on_sale_date date,
    CONSTRAINT ck_reader_history_issues_status
        CHECK (status IS NULL OR status IN ('read', 'unread'))
);

CREATE TABLE public.reader_history_threads (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    user_id integer,
    title character varying(200),
    format character varying(50),
    status character varying(20),
    queue_position integer,
    queue_position_is_manual boolean,
    queue_order_key bigint,
    is_blocked boolean,
    issues_remaining integer,
    publishing_run_complete boolean,
    notes text,
    is_test boolean,
    last_rating double precision,
    last_activity_at timestamp with time zone,
    catalog_series_id bigint,
    global_series_mapping_id integer,
    queue_exclusion_group_id integer,
    created_at timestamp with time zone,
    total_issues integer,
    next_unread_issue_id integer,
    reading_progress character varying(20),
    CONSTRAINT ck_reader_history_threads_status
        CHECK (status IS NULL OR status IN ('active', 'completed', 'excluded'))
);

-- Children of reader_history_threads. They stay typed and insert-only; the
-- composite primary key leads with history_record_id, so it also covers the
-- foreign key (ADR R3).
CREATE TABLE public.reader_history_blocked_thread_ids (
    history_record_id bigint NOT NULL
        REFERENCES public.reader_history_threads (history_record_id) ON DELETE CASCADE,
    "position" integer NOT NULL CHECK ("position" >= 0),
    blocked_thread_id integer,
    PRIMARY KEY (history_record_id, "position")
);

CREATE TABLE public.reader_history_blocked_issue_ids (
    history_record_id bigint NOT NULL
        REFERENCES public.reader_history_threads (history_record_id) ON DELETE CASCADE,
    "position" integer NOT NULL CHECK ("position" >= 0),
    blocked_issue_id integer,
    PRIMARY KEY (history_record_id, "position")
);

CREATE TABLE public.reader_history_manual_credits (
    history_record_id bigint NOT NULL
        REFERENCES public.reader_history_threads (history_record_id) ON DELETE CASCADE,
    "position" integer NOT NULL CHECK ("position" >= 0),
    name text NOT NULL,
    role text,
    person_comicvine_id bigint,
    PRIMARY KEY (history_record_id, "position"),
    CONSTRAINT ck_reader_history_manual_credits_name CHECK (btrim(name) <> ''),
    CONSTRAINT ck_reader_history_manual_credits_role
        CHECK (role IS NULL OR btrim(role) <> '')
);

CREATE TABLE public.reader_history_events_archive (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    type character varying(50),
    "timestamp" timestamp with time zone,
    die integer,
    result integer,
    selected_thread_id integer,
    selection_method character varying(50),
    rating double precision,
    issues_read integer,
    queue_move character varying(20),
    die_after integer,
    thread_id integer,
    issue_id integer,
    issue_number character varying(50),
    recommendation_reason_codes text[],
    source_roll_event_id integer,
    recommendation_context json,
    context json,
    rolling_recommendation_context json,
    user_id integer,
    linked_roll_event_id integer,
    rating_dice_event_id integer,
    dice_command_key text,
    issue_command_key text,
    roll_offer_key text,
    idempotency_key text,
    event_source text,
    undone_by_snapshot_id integer,
    undo_of_issue_read_operation bigint,
    session_id integer,
    CONSTRAINT ck_reader_history_events_type
        CHECK (type IS NULL OR type IN (
            'roll', 'rate', 'snooze', 'unsnooze', 'manual_die', 'reset_dice',
            'dismiss', 'undo', 'rolled_but_skipped', 'unskip', 'shuffle',
            'reorder', 'delete', 'issue_read', 'issue_unread', 'issue_command',
            'issue_deleted', 'issues_created', 'session_mode', 'reading_mode',
            'reading_graph_repair'
        ))
);

CREATE TABLE public.reader_history_issue_mappings (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    issue_id integer,
    external_identity_id integer,
    status character varying(20),
    evidence_source character varying(100),
    confidence double precision,
    created_at timestamp with time zone,
    updated_at timestamp with time zone,
    rejection_reason character varying(500),
    evidence_json json,
    CONSTRAINT ck_reader_history_issue_mappings_status
        CHECK (status IS NULL OR status IN
            ('unresolved', 'candidate', 'confirmed', 'rejected', 'deferred')),
    CONSTRAINT ck_reader_history_issue_mappings_confidence
        CHECK (confidence IS NULL OR (confidence >= 0 AND confidence <= 1))
);

CREATE TABLE public.reader_history_series_mappings (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    thread_id integer,
    external_identity_id integer,
    status character varying(20),
    evidence_source character varying(100),
    confidence double precision,
    created_at timestamp with time zone,
    updated_at timestamp with time zone,
    CONSTRAINT ck_reader_history_series_mappings_status
        CHECK (status IS NULL OR status IN
            ('unresolved', 'candidate', 'confirmed', 'rejected', 'deferred')),
    CONSTRAINT ck_reader_history_series_mappings_confidence
        CHECK (confidence IS NULL OR (confidence >= 0 AND confidence <= 1))
);

CREATE TABLE public.reader_history_metadata_corrections (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id integer,
    issue_id integer,
    field_name character varying(100),
    provider_value text,
    canonical_value text,
    provenance character varying(100),
    created_by integer,
    reverted_at timestamp with time zone,
    created_at timestamp with time zone,
    updated_at timestamp with time zone
);

CREATE TABLE public.reader_history_read_operation_items (
    history_record_id bigint PRIMARY KEY
        REFERENCES public.reader_history_records (id) ON DELETE CASCADE,
    reason text NOT NULL,
    archived_at timestamp with time zone NOT NULL,
    id bigint,
    operation_id bigint,
    issue_id integer,
    thread_id integer,
    issue_number character varying(50),
    previous_status character varying(20),
    previous_read_at timestamp with time zone,
    CONSTRAINT ck_reader_history_read_operation_items_status
        CHECK (previous_status IS NULL OR previous_status IN ('read', 'unread'))
);

-- Archived ids deliberately outlive the rows they name (V24 rule). The guard
-- reads schema comments, so every one carries the archive owner marker used
-- by the existing journal columns (ADR Appendix C, #7598).
COMMENT ON COLUMN public.reader_history_issues.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issues.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issues.catalog_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issues.merged_into_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issues.global_issue_mapping_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.user_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.catalog_series_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.global_series_mapping_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.queue_exclusion_group_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_threads.next_unread_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_blocked_thread_ids.blocked_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_blocked_issue_ids.blocked_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_manual_credits.person_comicvine_id IS 'external-id';
COMMENT ON COLUMN public.reader_history_events_archive.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.selected_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.source_roll_event_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.user_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.linked_roll_event_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.rating_dice_event_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.undone_by_snapshot_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.session_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issue_mappings.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issue_mappings.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issue_mappings.external_identity_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_issue_mappings.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.reader_history_series_mappings.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_series_mappings.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_series_mappings.external_identity_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_metadata_corrections.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_metadata_corrections.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_metadata_corrections.created_by IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_read_operation_items.id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_read_operation_items.operation_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_read_operation_items.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_read_operation_items.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.recommendation_context IS 'legacy: #7590';
COMMENT ON COLUMN public.reader_history_events_archive.context IS 'legacy: #7602';
COMMENT ON COLUMN public.reader_history_events_archive.rolling_recommendation_context IS 'legacy: #7590';

-- Archive rows are insert-only, like their journal parents (V24).
CREATE FUNCTION public.reader_history_archive_rows_immutable()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    -- purge_account deletes the journal rows; the cascade must pass here too.
    IF TG_OP = 'DELETE' AND public.account_purge_active() THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION
        'reader history archive rows are insert-only; set comic_pile.reader_history_maintenance=on only for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

DO $$
DECLARE
    archive_table text;
BEGIN
    FOREACH archive_table IN ARRAY ARRAY[
        'reader_history_issues', 'reader_history_threads',
        'reader_history_blocked_thread_ids',
        'reader_history_blocked_issue_ids',
        'reader_history_manual_credits',
        'reader_history_events_archive',
        'reader_history_issue_mappings',
        'reader_history_series_mappings',
        'reader_history_metadata_corrections',
        'reader_history_read_operation_items'
    ] LOOP
        EXECUTE format(
            'CREATE TRIGGER tr_%1$s_immutable BEFORE UPDATE OR DELETE ON public.%1$I '
            'FOR EACH ROW EXECUTE FUNCTION public.reader_history_archive_rows_immutable()',
            archive_table
        );
    END LOOP;
END;
$$;

-- Strict check before copying: count every row that cannot be represented and
-- refuse the whole migration if any exist, so nothing is lost silently.
DO $$
DECLARE
    invalid_rows bigint;
    invalid_sources bigint;
BEGIN
    SELECT count(*) INTO invalid_rows
    FROM public.reader_history_records AS r
    WHERE NOT public.reader_history_row_valid(r.source_table, r.row_data);

    IF invalid_rows > 0 THEN
        SELECT count(DISTINCT r.source_table) INTO invalid_sources
        FROM public.reader_history_records AS r
        WHERE NOT public.reader_history_row_valid(r.source_table, r.row_data);
        RAISE EXCEPTION
            'reader history archive normalization refused: % row(s) across % source table(s) do not parse into the typed archive shape; nothing was copied',
            invalid_rows, invalid_sources;
    END IF;
END;
$$;

-- Set-based, idempotent backfill. A rerun inserts nothing.
INSERT INTO public.reader_history_issues (
    history_record_id, reason, archived_at, id, thread_id, issue_number,
    status, read_at, created_at, "position", catalog_issue_id,
    merged_into_issue_id, merged_at, issue_number_alias,
    global_issue_mapping_id, on_sale_date
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    (r.row_data ->> 'thread_id')::integer,
    r.row_data ->> 'issue_number',
    r.row_data ->> 'status',
    (r.row_data ->> 'read_at')::timestamptz,
    (r.row_data ->> 'created_at')::timestamptz,
    (r.row_data ->> 'position')::integer,
    (r.row_data ->> 'catalog_issue_id')::bigint,
    (r.row_data ->> 'merged_into_issue_id')::integer,
    (r.row_data ->> 'merged_at')::timestamptz,
    r.row_data ->> 'issue_number_alias',
    (r.row_data ->> 'global_issue_mapping_id')::integer,
    (r.row_data ->> 'on_sale_date')::date
FROM public.reader_history_records AS r
WHERE r.source_table = 'issues'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_threads (
    history_record_id, reason, archived_at, id, user_id, title, format,
    status, queue_position, queue_position_is_manual, queue_order_key,
    is_blocked, issues_remaining, publishing_run_complete, notes, is_test,
    last_rating, last_activity_at, catalog_series_id,
    global_series_mapping_id, queue_exclusion_group_id, created_at,
    total_issues, next_unread_issue_id, reading_progress
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    (r.row_data ->> 'user_id')::integer,
    r.row_data ->> 'title',
    r.row_data ->> 'format',
    r.row_data ->> 'status',
    (r.row_data ->> 'queue_position')::integer,
    (r.row_data ->> 'queue_position_is_manual')::boolean,
    (r.row_data ->> 'queue_order_key')::bigint,
    (r.row_data ->> 'is_blocked')::boolean,
    (r.row_data ->> 'issues_remaining')::integer,
    (r.row_data ->> 'publishing_run_complete')::boolean,
    r.row_data ->> 'notes',
    (r.row_data ->> 'is_test')::boolean,
    (r.row_data ->> 'last_rating')::double precision,
    (r.row_data ->> 'last_activity_at')::timestamptz,
    (r.row_data ->> 'catalog_series_id')::bigint,
    (r.row_data ->> 'global_series_mapping_id')::integer,
    (r.row_data ->> 'queue_exclusion_group_id')::integer,
    (r.row_data ->> 'created_at')::timestamptz,
    (r.row_data ->> 'total_issues')::integer,
    (r.row_data ->> 'next_unread_issue_id')::integer,
    r.row_data ->> 'reading_progress'
FROM public.reader_history_records AS r
WHERE r.source_table = 'threads'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_blocked_thread_ids (
    history_record_id, "position", blocked_thread_id
)
SELECT
    r.id, (element.ordinality - 1)::integer, (element.value #>> '{}')::integer
FROM public.reader_history_records AS r
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(r.row_data -> 'blocked_by_thread_ids') = 'array'
         THEN r.row_data -> 'blocked_by_thread_ids' ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.source_table = 'threads'
ON CONFLICT (history_record_id, "position") DO NOTHING;

INSERT INTO public.reader_history_blocked_issue_ids (
    history_record_id, "position", blocked_issue_id
)
SELECT
    r.id, (element.ordinality - 1)::integer, (element.value #>> '{}')::integer
FROM public.reader_history_records AS r
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(r.row_data -> 'blocked_by_issue_ids') = 'array'
         THEN r.row_data -> 'blocked_by_issue_ids' ELSE '[]'::jsonb END
) WITH ORDINALITY AS element(value, ordinality)
WHERE r.source_table = 'threads'
ON CONFLICT (history_record_id, "position") DO NOTHING;

INSERT INTO public.reader_history_manual_credits (
    history_record_id, "position", name, role, person_comicvine_id
)
SELECT
    r.id, parsed."position", parsed.name, parsed.role, NULL
FROM public.reader_history_records AS r
CROSS JOIN LATERAL public.reader_history_manual_credits_parse(
    COALESCE(r.row_data -> 'manual_creator_credits', '[]'::jsonb)::json
) AS parsed
WHERE r.source_table = 'threads'
ON CONFLICT (history_record_id, "position") DO NOTHING;

INSERT INTO public.reader_history_events_archive (
    history_record_id, reason, archived_at, id, type, "timestamp", die,
    result, selected_thread_id, selection_method, rating, issues_read,
    queue_move, die_after, thread_id, issue_id, issue_number,
    recommendation_reason_codes, source_roll_event_id,
    recommendation_context, context, rolling_recommendation_context,
    user_id, linked_roll_event_id, rating_dice_event_id, dice_command_key,
    issue_command_key, roll_offer_key, idempotency_key, event_source,
    undone_by_snapshot_id, undo_of_issue_read_operation, session_id
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    r.row_data ->> 'type',
    (r.row_data ->> 'timestamp')::timestamptz,
    (r.row_data ->> 'die')::integer,
    (r.row_data ->> 'result')::integer,
    (r.row_data ->> 'selected_thread_id')::integer,
    r.row_data ->> 'selection_method',
    (r.row_data ->> 'rating')::double precision,
    (r.row_data ->> 'issues_read')::integer,
    r.row_data ->> 'queue_move',
    (r.row_data ->> 'die_after')::integer,
    (r.row_data ->> 'thread_id')::integer,
    (r.row_data ->> 'issue_id')::integer,
    r.row_data ->> 'issue_number',
    CASE WHEN jsonb_typeof(r.row_data -> 'recommendation_reason_codes') = 'array'
         THEN ARRAY(SELECT jsonb_array_elements_text(r.row_data -> 'recommendation_reason_codes'))
         ELSE NULL END,
    (r.row_data ->> 'source_roll_event_id')::integer,
    (r.row_data -> 'recommendation_context')::json,
    (r.row_data -> 'context')::json,
    (r.row_data -> 'rolling_recommendation_context')::json,
    (r.row_data ->> 'user_id')::integer,
    (r.row_data ->> 'linked_roll_event_id')::integer,
    (r.row_data ->> 'rating_dice_event_id')::integer,
    r.row_data ->> 'dice_command_key',
    r.row_data ->> 'issue_command_key',
    r.row_data ->> 'roll_offer_key',
    r.row_data ->> 'idempotency_key',
    r.row_data ->> 'event_source',
    (r.row_data ->> 'undone_by_snapshot_id')::integer,
    (r.row_data ->> 'undo_of_issue_read_operation')::bigint,
    (r.row_data ->> 'session_id')::integer
FROM public.reader_history_records AS r
WHERE r.source_table = 'events'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_issue_mappings (
    history_record_id, reason, archived_at, id, issue_id,
    external_identity_id, status, evidence_source, confidence, created_at,
    updated_at, rejection_reason, evidence_json
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    (r.row_data ->> 'issue_id')::integer,
    (r.row_data ->> 'external_identity_id')::integer,
    r.row_data ->> 'status',
    r.row_data ->> 'evidence_source',
    (r.row_data ->> 'confidence')::double precision,
    (r.row_data ->> 'created_at')::timestamptz,
    (r.row_data ->> 'updated_at')::timestamptz,
    r.row_data ->> 'rejection_reason',
    (r.row_data -> 'evidence_json')::json
FROM public.reader_history_records AS r
WHERE r.source_table = 'issue_external_identity_mappings'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_series_mappings (
    history_record_id, reason, archived_at, id, thread_id,
    external_identity_id, status, evidence_source, confidence, created_at,
    updated_at
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    (r.row_data ->> 'thread_id')::integer,
    (r.row_data ->> 'external_identity_id')::integer,
    r.row_data ->> 'status',
    r.row_data ->> 'evidence_source',
    (r.row_data ->> 'confidence')::double precision,
    (r.row_data ->> 'created_at')::timestamptz,
    (r.row_data ->> 'updated_at')::timestamptz
FROM public.reader_history_records AS r
WHERE r.source_table = 'thread_external_series_mappings'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_metadata_corrections (
    history_record_id, reason, archived_at, id, issue_id, field_name,
    provider_value, canonical_value, provenance, created_by, reverted_at,
    created_at, updated_at
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::integer,
    (r.row_data ->> 'issue_id')::integer,
    r.row_data ->> 'field_name',
    r.row_data ->> 'provider_value',
    r.row_data ->> 'canonical_value',
    r.row_data ->> 'provenance',
    (r.row_data ->> 'created_by')::integer,
    (r.row_data ->> 'reverted_at')::timestamptz,
    (r.row_data ->> 'created_at')::timestamptz,
    (r.row_data ->> 'updated_at')::timestamptz
FROM public.reader_history_records AS r
WHERE r.source_table = 'issue_metadata_corrections'
ON CONFLICT (history_record_id) DO NOTHING;

INSERT INTO public.reader_history_read_operation_items (
    history_record_id, reason, archived_at, id, operation_id, issue_id,
    thread_id, issue_number, previous_status, previous_read_at
)
SELECT
    r.id, r.reason, r.recorded_at,
    (r.row_data ->> 'id')::bigint,
    (r.row_data ->> 'operation_id')::bigint,
    (r.row_data ->> 'issue_id')::integer,
    (r.row_data ->> 'thread_id')::integer,
    r.row_data ->> 'issue_number',
    r.row_data ->> 'previous_status',
    (r.row_data ->> 'previous_read_at')::timestamptz
FROM public.reader_history_records AS r
WHERE r.source_table = 'issue_read_operation_items'
ON CONFLICT (history_record_id) DO NOTHING;

-- Dual write for every new archive row, called by archive_reader_history().
-- Best-effort: a malformed row must never block the product mutation that the
-- journal already recorded, so an error becomes a warning.
CREATE FUNCTION public.reader_history_archive_typed(
    p_history_id bigint,
    p_source_table text,
    p_reason text,
    p_archived_at timestamp with time zone,
    p_row jsonb
)
RETURNS void
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
BEGIN
    IF NOT public.reader_history_row_valid(p_source_table, p_row) THEN
        RAISE WARNING 'reader history typed archive skipped % row %: shape does not match', p_source_table, p_history_id;
        RETURN;
    END IF;

    IF p_source_table = 'issues' THEN
        INSERT INTO public.reader_history_issues (
            history_record_id, reason, archived_at, id, thread_id,
            issue_number, status, read_at, created_at, "position",
            catalog_issue_id, merged_into_issue_id, merged_at,
            issue_number_alias, global_issue_mapping_id, on_sale_date
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, (p_row ->> 'thread_id')::integer,
            p_row ->> 'issue_number', p_row ->> 'status',
            (p_row ->> 'read_at')::timestamptz,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'position')::integer,
            (p_row ->> 'catalog_issue_id')::bigint,
            (p_row ->> 'merged_into_issue_id')::integer,
            (p_row ->> 'merged_at')::timestamptz,
            p_row ->> 'issue_number_alias',
            (p_row ->> 'global_issue_mapping_id')::integer,
            (p_row ->> 'on_sale_date')::date
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'threads' THEN
        INSERT INTO public.reader_history_threads (
            history_record_id, reason, archived_at, id, user_id, title,
            format, status, queue_position, queue_position_is_manual,
            queue_order_key, is_blocked, issues_remaining,
            publishing_run_complete, notes, is_test, last_rating,
            last_activity_at, catalog_series_id, global_series_mapping_id,
            queue_exclusion_group_id, created_at, total_issues,
            next_unread_issue_id, reading_progress
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, (p_row ->> 'user_id')::integer,
            p_row ->> 'title', p_row ->> 'format', p_row ->> 'status',
            (p_row ->> 'queue_position')::integer,
            (p_row ->> 'queue_position_is_manual')::boolean,
            (p_row ->> 'queue_order_key')::bigint,
            (p_row ->> 'is_blocked')::boolean,
            (p_row ->> 'issues_remaining')::integer,
            (p_row ->> 'publishing_run_complete')::boolean,
            p_row ->> 'notes', (p_row ->> 'is_test')::boolean,
            (p_row ->> 'last_rating')::double precision,
            (p_row ->> 'last_activity_at')::timestamptz,
            (p_row ->> 'catalog_series_id')::bigint,
            (p_row ->> 'global_series_mapping_id')::integer,
            (p_row ->> 'queue_exclusion_group_id')::integer,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'total_issues')::integer,
            (p_row ->> 'next_unread_issue_id')::integer,
            p_row ->> 'reading_progress'
        ) ON CONFLICT (history_record_id) DO NOTHING;
        INSERT INTO public.reader_history_blocked_thread_ids (
            history_record_id, "position", blocked_thread_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer, (e.value #>> '{}')::integer
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(p_row -> 'blocked_by_thread_ids') = 'array'
                 THEN p_row -> 'blocked_by_thread_ids' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS e(value, ordinality)
        ON CONFLICT (history_record_id, "position") DO NOTHING;
        INSERT INTO public.reader_history_blocked_issue_ids (
            history_record_id, "position", blocked_issue_id
        )
        SELECT p_history_id, (e.ordinality - 1)::integer, (e.value #>> '{}')::integer
        FROM jsonb_array_elements(
            CASE WHEN jsonb_typeof(p_row -> 'blocked_by_issue_ids') = 'array'
                 THEN p_row -> 'blocked_by_issue_ids' ELSE '[]'::jsonb END
        ) WITH ORDINALITY AS e(value, ordinality)
        ON CONFLICT (history_record_id, "position") DO NOTHING;
        INSERT INTO public.reader_history_manual_credits (
            history_record_id, "position", name, role, person_comicvine_id
        )
        SELECT p_history_id, parsed."position", parsed.name, parsed.role, NULL
        FROM public.reader_history_manual_credits_parse(
            COALESCE(p_row -> 'manual_creator_credits', '[]'::jsonb)::json
        ) AS parsed
        ON CONFLICT (history_record_id, "position") DO NOTHING;
    ELSIF p_source_table = 'events' THEN
        INSERT INTO public.reader_history_events_archive (
            history_record_id, reason, archived_at, id, type, "timestamp",
            die, result, selected_thread_id, selection_method, rating,
            issues_read, queue_move, die_after, thread_id, issue_id,
            issue_number, recommendation_reason_codes, source_roll_event_id,
            recommendation_context, context, rolling_recommendation_context,
            user_id, linked_roll_event_id, rating_dice_event_id,
            dice_command_key, issue_command_key, roll_offer_key,
            idempotency_key, event_source, undone_by_snapshot_id,
            undo_of_issue_read_operation, session_id
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, p_row ->> 'type',
            (p_row ->> 'timestamp')::timestamptz,
            (p_row ->> 'die')::integer, (p_row ->> 'result')::integer,
            (p_row ->> 'selected_thread_id')::integer,
            p_row ->> 'selection_method',
            (p_row ->> 'rating')::double precision,
            (p_row ->> 'issues_read')::integer, p_row ->> 'queue_move',
            (p_row ->> 'die_after')::integer, (p_row ->> 'thread_id')::integer,
            (p_row ->> 'issue_id')::integer, p_row ->> 'issue_number',
            CASE WHEN jsonb_typeof(p_row -> 'recommendation_reason_codes') = 'array'
                 THEN ARRAY(SELECT jsonb_array_elements_text(p_row -> 'recommendation_reason_codes'))
                 ELSE NULL END,
            (p_row ->> 'source_roll_event_id')::integer,
            (p_row -> 'recommendation_context')::json,
            (p_row -> 'context')::json,
            (p_row -> 'rolling_recommendation_context')::json,
            (p_row ->> 'user_id')::integer,
            (p_row ->> 'linked_roll_event_id')::integer,
            (p_row ->> 'rating_dice_event_id')::integer,
            p_row ->> 'dice_command_key', p_row ->> 'issue_command_key',
            p_row ->> 'roll_offer_key', p_row ->> 'idempotency_key',
            p_row ->> 'event_source',
            (p_row ->> 'undone_by_snapshot_id')::integer,
            (p_row ->> 'undo_of_issue_read_operation')::bigint,
            (p_row ->> 'session_id')::integer
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'issue_external_identity_mappings' THEN
        INSERT INTO public.reader_history_issue_mappings (
            history_record_id, reason, archived_at, id, issue_id,
            external_identity_id, status, evidence_source, confidence,
            created_at, updated_at, rejection_reason, evidence_json
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, (p_row ->> 'issue_id')::integer,
            (p_row ->> 'external_identity_id')::integer, p_row ->> 'status',
            p_row ->> 'evidence_source',
            (p_row ->> 'confidence')::double precision,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz,
            p_row ->> 'rejection_reason',
            (p_row -> 'evidence_json')::json
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'thread_external_series_mappings' THEN
        INSERT INTO public.reader_history_series_mappings (
            history_record_id, reason, archived_at, id, thread_id,
            external_identity_id, status, evidence_source, confidence,
            created_at, updated_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, (p_row ->> 'thread_id')::integer,
            (p_row ->> 'external_identity_id')::integer, p_row ->> 'status',
            p_row ->> 'evidence_source',
            (p_row ->> 'confidence')::double precision,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'issue_metadata_corrections' THEN
        INSERT INTO public.reader_history_metadata_corrections (
            history_record_id, reason, archived_at, id, issue_id, field_name,
            provider_value, canonical_value, provenance, created_by,
            reverted_at, created_at, updated_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::integer, (p_row ->> 'issue_id')::integer,
            p_row ->> 'field_name', p_row ->> 'provider_value',
            p_row ->> 'canonical_value', p_row ->> 'provenance',
            (p_row ->> 'created_by')::integer,
            (p_row ->> 'reverted_at')::timestamptz,
            (p_row ->> 'created_at')::timestamptz,
            (p_row ->> 'updated_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    ELSIF p_source_table = 'issue_read_operation_items' THEN
        INSERT INTO public.reader_history_read_operation_items (
            history_record_id, reason, archived_at, id, operation_id,
            issue_id, thread_id, issue_number, previous_status,
            previous_read_at
        ) VALUES (
            p_history_id, p_reason, p_archived_at,
            (p_row ->> 'id')::bigint, (p_row ->> 'operation_id')::bigint,
            (p_row ->> 'issue_id')::integer, (p_row ->> 'thread_id')::integer,
            p_row ->> 'issue_number', p_row ->> 'previous_status',
            (p_row ->> 'previous_read_at')::timestamptz
        ) ON CONFLICT (history_record_id) DO NOTHING;
    END IF;
EXCEPTION WHEN others THEN
    RAISE WARNING 'reader history typed archive skipped % row %: %', p_source_table, p_history_id, SQLERRM;
END;
$$;

-- Keep the V24 journal writer, and dual-write the typed row in the same
-- trigger call.
CREATE OR REPLACE FUNCTION public.archive_reader_history()
RETURNS trigger
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = pg_catalog, public
AS $$
DECLARE
    old_data jsonb := to_jsonb(OLD);
    new_data jsonb;
    v_operation text := lower(TG_OP);
    v_reason text;
    v_user_id integer;
    v_thread_id integer;
    v_issue_id integer;
    v_issue_number character varying(50);
    v_event_type character varying(50);
    v_rating double precision;
    v_occurred_at timestamp with time zone;
    v_history_id bigint;
BEGIN
    -- A sanctioned account purge removes the account's rows without a copy.
    IF public.account_purge_active() THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;

    IF TG_OP = 'UPDATE' THEN
        new_data := to_jsonb(NEW);
    END IF;

    IF TG_TABLE_NAME = 'events' AND TG_OP = 'UPDATE' AND
       (old_data -> 'issue_id', old_data -> 'thread_id', old_data -> 'rating',
        old_data -> 'type', old_data -> 'issue_number', old_data -> 'user_id',
        old_data -> 'timestamp', old_data -> 'source_roll_event_id')
       IS NOT DISTINCT FROM
       (new_data -> 'issue_id', new_data -> 'thread_id', new_data -> 'rating',
        new_data -> 'type', new_data -> 'issue_number', new_data -> 'user_id',
        new_data -> 'timestamp', new_data -> 'source_roll_event_id')
    THEN
        RETURN NEW;
    END IF;

    v_user_id := (old_data ->> 'user_id')::integer;
    v_thread_id := (old_data ->> 'thread_id')::integer;
    v_issue_id := (old_data ->> 'issue_id')::integer;
    v_issue_number := old_data ->> 'issue_number';
    v_event_type := old_data ->> 'type';
    v_rating := (old_data ->> 'rating')::double precision;
    v_occurred_at := COALESCE(
        (old_data ->> 'timestamp')::timestamp with time zone,
        (old_data ->> 'read_at')::timestamp with time zone,
        (old_data ->> 'created_at')::timestamp with time zone,
        (old_data ->> 'updated_at')::timestamp with time zone,
        now());

    IF TG_TABLE_NAME = 'events' THEN
        v_reason := CASE
            WHEN TG_OP = 'DELETE' THEN 'event_deleted'
            WHEN OLD.issue_id IS DISTINCT FROM NEW.issue_id THEN 'event_issue_reassociated'
            WHEN OLD.thread_id IS DISTINCT FROM NEW.thread_id THEN 'event_thread_reassociated'
            WHEN OLD.rating IS DISTINCT FROM NEW.rating THEN 'event_rating_changed'
            WHEN OLD.type IS DISTINCT FROM NEW.type THEN 'event_type_changed'
            WHEN OLD.issue_number IS DISTINCT FROM NEW.issue_number THEN 'event_issue_number_cleared'
            WHEN OLD.source_roll_event_id IS DISTINCT FROM NEW.source_roll_event_id THEN 'event_provenance_changed'
            ELSE 'event_identity_changed'
        END;
    ELSIF TG_TABLE_NAME = 'issues' THEN
        v_reason := 'issue_deleted';
        v_issue_id := OLD.id;
        v_issue_number := OLD.issue_number;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.read_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'threads' THEN
        v_reason := 'thread_deleted';
        v_thread_id := OLD.id;
        v_issue_id := NULL;
        v_issue_number := NULL;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.last_activity_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'issue_external_identity_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'issue_identity_mapping_deleted'
            ELSE 'issue_identity_mapping_reassociated' END;
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'thread_external_series_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'thread_series_mapping_deleted'
            ELSE 'thread_series_mapping_reassociated' END;
        v_thread_id := OLD.thread_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'issue_metadata_corrections' THEN
        v_reason := 'issue_metadata_correction_deleted';
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.created_at;
    ELSIF TG_TABLE_NAME = 'issue_read_operation_items' THEN
        v_reason := 'issue_read_operation_item_deleted';
        v_issue_id := OLD.issue_id;
        v_thread_id := OLD.thread_id;
        v_issue_number := OLD.issue_number;
        v_occurred_at := now();
    ELSE
        v_reason := TG_TABLE_NAME || '_' || v_operation;
    END IF;

    IF v_user_id IS NULL AND v_thread_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id FROM public.threads t WHERE t.id = v_thread_id;
    END IF;
    IF v_user_id IS NULL AND v_issue_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id
        FROM public.issues i
        JOIN public.threads t ON t.id = i.thread_id
        WHERE i.id = v_issue_id;
    END IF;

    INSERT INTO public.reader_history_records (
        source_table, source_id, operation, reason, user_id, thread_id,
        issue_id, issue_number, event_type, rating, occurred_at, row_data
    ) VALUES (
        TG_TABLE_NAME, (old_data ->> 'id')::bigint, v_operation, v_reason,
        v_user_id, v_thread_id, v_issue_id, v_issue_number, v_event_type,
        v_rating, v_occurred_at, old_data
    ) RETURNING id INTO v_history_id;

    PERFORM public.reader_history_archive_typed(
        v_history_id, TG_TABLE_NAME, v_reason, now(), old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END;
$$;

-- Rebuild one archived event row as JSON from the typed archive row. The view
-- reads this function, so no reader touches reader_history_records.row_data.
REVOKE EXECUTE ON FUNCTION public.reader_history_archive_typed(bigint, text, text, timestamp with time zone, jsonb) FROM PUBLIC;

CREATE FUNCTION public.reader_history_events_row_json(p_history_id bigint)
RETURNS jsonb
LANGUAGE plpgsql
STABLE
AS $$
DECLARE
    result jsonb;
BEGIN
    SELECT jsonb_build_object(
        'id', e.id,
        'type', e.type,
        'timestamp', e."timestamp",
        'die', e.die,
        'result', e.result,
        'selected_thread_id', e.selected_thread_id,
        'selection_method', e.selection_method,
        'rating', e.rating,
        'issues_read', e.issues_read,
        'queue_move', e.queue_move,
        'die_after', e.die_after,
        'thread_id', e.thread_id,
        'issue_id', e.issue_id,
        'issue_number', e.issue_number,
        'recommendation_reason_codes', to_jsonb(e.recommendation_reason_codes),
        'source_roll_event_id', e.source_roll_event_id,
        'recommendation_context', e.recommendation_context,
        'context', e.context,
        'rolling_recommendation_context', e.rolling_recommendation_context,
        'user_id', e.user_id,
        'linked_roll_event_id', e.linked_roll_event_id,
        'rating_dice_event_id', e.rating_dice_event_id,
        'dice_command_key', e.dice_command_key,
        'issue_command_key', e.issue_command_key,
        'roll_offer_key', e.roll_offer_key,
        'idempotency_key', e.idempotency_key,
        'event_source', e.event_source,
        'undone_by_snapshot_id', e.undone_by_snapshot_id,
        'undo_of_issue_read_operation', e.undo_of_issue_read_operation,
        'session_id', e.session_id
    )
    INTO result
    FROM public.reader_history_events_archive AS e
    WHERE e.history_record_id = $1;
    RETURN result;
END;
$$;

CREATE OR REPLACE VIEW public.reader_history_events AS
SELECT r.id AS history_id,
       e.id::bigint AS event_id,
       r.operation,
       e.reason,
       e.user_id,
       e.thread_id,
       e.issue_id,
       e.issue_number,
       e.type AS event_type,
       e.rating,
       e."timestamp" AS occurred_at,
       public.reader_history_events_row_json(e.history_record_id) AS row_data,
       e.archived_at AS recorded_at
FROM public.reader_history_records AS r
JOIN public.reader_history_events_archive AS e
  ON e.history_record_id = r.id
WHERE r.source_table = 'events';
