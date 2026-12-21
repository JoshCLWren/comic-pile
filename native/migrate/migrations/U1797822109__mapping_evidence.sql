-- #7641 Mapping evidence 1/4: a typed `mapping_evidence` table, and the copy
-- of `issue_external_identity_mappings.evidence_json` into it.
--
-- Additive only (owner rule): this file creates tables, indexes and
-- functions, and copies data. It drops nothing and does not change or delete
-- existing rows. The JSON column stays until its separate drop step (#7658).
--
-- Shape shared by the four mapping evidence issues (#7641 to #7644):
-- * `mapping_evidence` holds one row for each evidence source row. Five
--   nullable foreign keys form an exclusive arc: exactly one is set. Each has
--   a partial unique index, so each source row has at most one evidence row.
--   #7642 to #7644 only add their own copy and trigger.
-- * Typed columns hold the known keys. `method` merges into `match_method`.
--   Digit strings in id columns become bigint. A JSON number or boolean in
--   a text column becomes its text.
-- * `mapping_evidence_repairs` holds what a typed column cannot hold, so
--   nothing is lost. `repair_tag` is one of:
--     - the JSON key of a one-off repair note (`repair`, `precedence_*`,
--       `repair_*`). `field` is the note's own key, or '' for a scalar note.
--     - `null`: the key was present with a JSON null.
--     - `method`: `method` and `match_method` were both present and differ.
--       `match_method` keeps the `match_method` value.
--     - `dangling`: `thread_id` names a thread that does not exist. The
--       typed column stays NULL.
--     - `unparsed`: an unknown key, or a value that does not fit its column.
--   `value` is the JSON text of the original value.
--
-- Dual write by construction: a trigger on `issue_external_identity_mappings`
-- copies `evidence_json` into the typed tables on every insert and on every
-- update of that column. The app keeps writing the JSON column, so a rollback
-- of the app is safe. At run time a value that does not fit goes to
-- `unparsed`, and the user's write never fails. The backfill below is strict:
-- it RAISEs if any copied value does not fit, so no deploy loses data
-- silently.
--
-- Typed columns follow the measured production shapes (read-only preflight,
-- 2026-12-21, RECEIPT-63: 28,213 source rows, all object documents, 28,080
-- copyable and 133 RAISE on the first head). read_via_reprint held TEXT in 36
-- rows (one reprint collection title, not a flag), so its column is TEXT.
-- restores_declared_run held an INTEGER in 24 rows (one id, not a flag), so
-- its column is BIGINT. Each of the 21 unknown key/type pairs the preflight
-- counted has a column, typed from the counted JSON type (string -> TEXT,
-- boolean -> BOOLEAN, number -> NUMERIC). The strict backfill below still
-- RAISEs on a value that fits no column. The column type plus
-- `mapping_evidence_parse` pin each shape; no value CHECK is added because a
-- CHECK that rejected a future value would make the trigger refuse a user's
-- write, which the dual-write contract forbids.

CREATE TABLE public.mapping_evidence (
    id BIGSERIAL PRIMARY KEY,
    issue_identity_mapping_id INTEGER
        REFERENCES public.issue_external_identity_mappings (id) ON DELETE CASCADE,
    global_issue_mapping_id INTEGER
        REFERENCES public.global_comicvine_issue_mappings (id) ON DELETE CASCADE,
    mapping_conflict_id INTEGER
        REFERENCES public.global_comicvine_mapping_conflicts (id) ON DELETE CASCADE,
    global_series_mapping_id INTEGER
        REFERENCES public.global_comicvine_series_mappings (id) ON DELETE CASCADE,
    unresolved_reference_id INTEGER
        REFERENCES public.global_cbl_definition_unresolved_references (id) ON DELETE CASCADE,
    source TEXT,
    match_method TEXT,
    volume_id BIGINT,
    comicvine_volume_id BIGINT,
    comicvine_issue_id BIGINT,
    issue_label TEXT,
    issue_number TEXT,
    thread_id INTEGER REFERENCES public.threads (id) ON DELETE SET NULL,
    thread_title TEXT,
    title_score NUMERIC,
    year_compatible BOOLEAN,
    verification TEXT,
    rich_metadata_ingested BOOLEAN,
    source_path TEXT,
    source_position INTEGER,
    source_row INTEGER,
    source_title TEXT,
    source_release_date DATE,
    source_list_id INTEGER,
    repository TEXT,
    revision_sha TEXT,
    content_hash TEXT,
    locg_logical_id TEXT,
    series_external_id TEXT,
    read_via_reprint TEXT,
    reason TEXT,
    prior_pointer BIGINT,
    restores_declared_run BIGINT,
    "position" INTEGER,
    -- Unknown keys measured in production, one column per key/type pair.
    verified TEXT,
    approved_by_user BOOLEAN,
    "number" TEXT,
    source_url TEXT,
    user_confirmed_read_date TEXT,
    work TEXT,
    corrected_at TEXT,
    verified_from TEXT,
    verified_external_issue_url TEXT,
    note TEXT,
    edition TEXT,
    external_issue_id TEXT,
    verified_on TEXT,
    url TEXT,
    owner_repair TEXT,
    checked_at TEXT,
    local_issue_label TEXT,
    "date" TEXT,
    prior_status_6517 TEXT,
    provider_issue_number TEXT,
    provider_volume_id NUMERIC,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT ck_mapping_evidence_one_source CHECK (
        num_nonnulls(
            issue_identity_mapping_id,
            global_issue_mapping_id,
            mapping_conflict_id,
            global_series_mapping_id,
            unresolved_reference_id
        ) = 1
    )
);

CREATE UNIQUE INDEX ux_mapping_evidence_issue_identity_mapping
    ON public.mapping_evidence (issue_identity_mapping_id)
    WHERE issue_identity_mapping_id IS NOT NULL;
CREATE UNIQUE INDEX ux_mapping_evidence_global_issue_mapping
    ON public.mapping_evidence (global_issue_mapping_id)
    WHERE global_issue_mapping_id IS NOT NULL;
CREATE UNIQUE INDEX ux_mapping_evidence_mapping_conflict
    ON public.mapping_evidence (mapping_conflict_id)
    WHERE mapping_conflict_id IS NOT NULL;
CREATE UNIQUE INDEX ux_mapping_evidence_global_series_mapping
    ON public.mapping_evidence (global_series_mapping_id)
    WHERE global_series_mapping_id IS NOT NULL;
CREATE UNIQUE INDEX ux_mapping_evidence_unresolved_reference
    ON public.mapping_evidence (unresolved_reference_id)
    WHERE unresolved_reference_id IS NOT NULL;
CREATE INDEX ix_mapping_evidence_thread_id
    ON public.mapping_evidence (thread_id)
    WHERE thread_id IS NOT NULL;

CREATE TABLE public.mapping_evidence_repairs (
    id BIGSERIAL PRIMARY KEY,
    evidence_id BIGINT NOT NULL REFERENCES public.mapping_evidence (id) ON DELETE CASCADE,
    repair_tag TEXT NOT NULL,
    field TEXT NOT NULL,
    value TEXT NOT NULL,
    CONSTRAINT ux_mapping_evidence_repairs_tag_field UNIQUE (evidence_id, repair_tag, field),
    CONSTRAINT ck_mapping_evidence_repairs_tag CHECK (
        repair_tag IN ('null', 'method', 'dangling', 'unparsed')
        OR repair_tag ~ '^(repair|precedence_)'
    )
);

-- The known keys and the kind of column each one fills.
CREATE FUNCTION public.mapping_evidence_key_kind(p_key TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE p_key
        WHEN 'source' THEN 'text'
        WHEN 'match_method' THEN 'text'
        WHEN 'method' THEN 'text'
        WHEN 'volume_id' THEN 'bigint'
        WHEN 'comicvine_volume_id' THEN 'bigint'
        WHEN 'comicvine_issue_id' THEN 'bigint'
        WHEN 'issue_label' THEN 'text'
        WHEN 'issue_number' THEN 'text'
        WHEN 'thread_id' THEN 'int'
        WHEN 'thread_title' THEN 'text'
        WHEN 'title_score' THEN 'numeric'
        WHEN 'year_compatible' THEN 'bool'
        WHEN 'verification' THEN 'text'
        WHEN 'rich_metadata_ingested' THEN 'bool'
        WHEN 'source_path' THEN 'text'
        WHEN 'source_position' THEN 'int'
        WHEN 'source_row' THEN 'int'
        WHEN 'source_title' THEN 'text'
        WHEN 'source_release_date' THEN 'date'
        WHEN 'source_list_id' THEN 'int'
        WHEN 'repository' THEN 'text'
        WHEN 'revision_sha' THEN 'text'
        WHEN 'content_hash' THEN 'text'
        WHEN 'locg_logical_id' THEN 'text'
        WHEN 'series_external_id' THEN 'text'
        WHEN 'read_via_reprint' THEN 'text'
        WHEN 'reason' THEN 'text'
        WHEN 'prior_pointer' THEN 'bigint'
        WHEN 'restores_declared_run' THEN 'bigint'
        WHEN 'position' THEN 'int'
        WHEN 'verified' THEN 'text'
        WHEN 'approved_by_user' THEN 'bool'
        WHEN 'number' THEN 'text'
        WHEN 'source_url' THEN 'text'
        WHEN 'user_confirmed_read_date' THEN 'text'
        WHEN 'work' THEN 'text'
        WHEN 'corrected_at' THEN 'text'
        WHEN 'verified_from' THEN 'text'
        WHEN 'verified_external_issue_url' THEN 'text'
        WHEN 'note' THEN 'text'
        WHEN 'edition' THEN 'text'
        WHEN 'external_issue_id' THEN 'text'
        WHEN 'verified_on' THEN 'text'
        WHEN 'url' THEN 'text'
        WHEN 'owner_repair' THEN 'text'
        WHEN 'checked_at' THEN 'text'
        WHEN 'local_issue_label' THEN 'text'
        WHEN 'date' THEN 'text'
        WHEN 'prior_status_6517' THEN 'text'
        WHEN 'provider_issue_number' THEN 'text'
        WHEN 'provider_volume_id' THEN 'numeric'
    END
$$;

-- The canonical text of one JSON value for a column kind, or NULL when the
-- value does not fit that kind.
CREATE FUNCTION public.mapping_evidence_parse(p_kind TEXT, p_value JSONB) RETURNS TEXT
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    value_type TEXT := jsonb_typeof(p_value);
    raw TEXT := p_value #>> '{}';
BEGIN
    IF value_type IS NULL OR value_type NOT IN ('string', 'number', 'boolean') THEN
        RETURN NULL;
    END IF;
    IF p_kind = 'text' THEN
        RETURN raw;
    ELSIF p_kind = 'bigint' THEN
        IF value_type <> 'boolean' AND raw ~ '^-?[0-9]{1,18}$' THEN
            RETURN raw::BIGINT::TEXT;
        END IF;
    ELSIF p_kind = 'int' THEN
        IF value_type <> 'boolean' AND raw ~ '^-?[0-9]{1,9}$' THEN
            RETURN raw::INTEGER::TEXT;
        END IF;
    ELSIF p_kind = 'numeric' THEN
        IF value_type = 'number'
           OR (value_type = 'string' AND raw ~ '^-?[0-9]+(\.[0-9]+)?$') THEN
            RETURN raw::NUMERIC::TEXT;
        END IF;
    ELSIF p_kind = 'bool' THEN
        IF value_type = 'boolean'
           OR (value_type = 'string' AND raw IN ('true', 'false')) THEN
            RETURN raw;
        END IF;
    ELSIF p_kind = 'date' THEN
        IF value_type = 'string' AND raw ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' THEN
            BEGIN
                RETURN to_char(raw::DATE, 'YYYY-MM-DD');
            EXCEPTION WHEN others THEN
                RETURN NULL;
            END;
        END IF;
    END IF;
    RETURN NULL;
END
$$;

-- Writes one evidence object into an existing `mapping_evidence` row and its
-- repair rows. Returns how many values went to `unparsed`.
CREATE FUNCTION public.mapping_evidence_write(p_evidence_id BIGINT, p_doc JSONB) RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    doc JSONB := CASE WHEN jsonb_typeof(p_doc) = 'object' THEN p_doc ELSE '{}'::JSONB END;
    entry RECORD;
    note RECORD;
    kind TEXT;
    parsed TEXT;
    unparsed INTEGER := 0;
    thread_text TEXT;
BEGIN
    DELETE FROM public.mapping_evidence_repairs WHERE evidence_id = p_evidence_id;

    IF jsonb_typeof(p_doc) IS DISTINCT FROM 'object' THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'unparsed', '', COALESCE(p_doc::TEXT, 'null'));
        unparsed := 1;
    END IF;

    thread_text := public.mapping_evidence_parse('int', doc -> 'thread_id');
    IF thread_text IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.threads WHERE id = thread_text::INTEGER) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'thread_id', (doc -> 'thread_id')::TEXT);
        thread_text := NULL;
    END IF;

    UPDATE public.mapping_evidence SET
        source = public.mapping_evidence_parse('text', doc -> 'source'),
        match_method = COALESCE(
            public.mapping_evidence_parse('text', doc -> 'match_method'),
            public.mapping_evidence_parse('text', doc -> 'method')
        ),
        volume_id = public.mapping_evidence_parse('bigint', doc -> 'volume_id')::BIGINT,
        comicvine_volume_id = public.mapping_evidence_parse('bigint', doc -> 'comicvine_volume_id')::BIGINT,
        comicvine_issue_id = public.mapping_evidence_parse('bigint', doc -> 'comicvine_issue_id')::BIGINT,
        issue_label = public.mapping_evidence_parse('text', doc -> 'issue_label'),
        issue_number = public.mapping_evidence_parse('text', doc -> 'issue_number'),
        thread_id = thread_text::INTEGER,
        thread_title = public.mapping_evidence_parse('text', doc -> 'thread_title'),
        title_score = public.mapping_evidence_parse('numeric', doc -> 'title_score')::NUMERIC,
        year_compatible = public.mapping_evidence_parse('bool', doc -> 'year_compatible')::BOOLEAN,
        verification = public.mapping_evidence_parse('text', doc -> 'verification'),
        rich_metadata_ingested = public.mapping_evidence_parse('bool', doc -> 'rich_metadata_ingested')::BOOLEAN,
        source_path = public.mapping_evidence_parse('text', doc -> 'source_path'),
        source_position = public.mapping_evidence_parse('int', doc -> 'source_position')::INTEGER,
        source_row = public.mapping_evidence_parse('int', doc -> 'source_row')::INTEGER,
        source_title = public.mapping_evidence_parse('text', doc -> 'source_title'),
        source_release_date = public.mapping_evidence_parse('date', doc -> 'source_release_date')::DATE,
        source_list_id = public.mapping_evidence_parse('int', doc -> 'source_list_id')::INTEGER,
        repository = public.mapping_evidence_parse('text', doc -> 'repository'),
        revision_sha = public.mapping_evidence_parse('text', doc -> 'revision_sha'),
        content_hash = public.mapping_evidence_parse('text', doc -> 'content_hash'),
        locg_logical_id = public.mapping_evidence_parse('text', doc -> 'locg_logical_id'),
        series_external_id = public.mapping_evidence_parse('text', doc -> 'series_external_id'),
        read_via_reprint = public.mapping_evidence_parse('text', doc -> 'read_via_reprint'),
        reason = public.mapping_evidence_parse('text', doc -> 'reason'),
        prior_pointer = public.mapping_evidence_parse('bigint', doc -> 'prior_pointer')::BIGINT,
        restores_declared_run = public.mapping_evidence_parse('bigint', doc -> 'restores_declared_run')::BIGINT,
        "position" = public.mapping_evidence_parse('int', doc -> 'position')::INTEGER,
        verified = public.mapping_evidence_parse('text', doc -> 'verified'),
        approved_by_user = public.mapping_evidence_parse('bool', doc -> 'approved_by_user')::BOOLEAN,
        "number" = public.mapping_evidence_parse('text', doc -> 'number'),
        source_url = public.mapping_evidence_parse('text', doc -> 'source_url'),
        user_confirmed_read_date = public.mapping_evidence_parse('text', doc -> 'user_confirmed_read_date'),
        work = public.mapping_evidence_parse('text', doc -> 'work'),
        corrected_at = public.mapping_evidence_parse('text', doc -> 'corrected_at'),
        verified_from = public.mapping_evidence_parse('text', doc -> 'verified_from'),
        verified_external_issue_url = public.mapping_evidence_parse('text', doc -> 'verified_external_issue_url'),
        note = public.mapping_evidence_parse('text', doc -> 'note'),
        edition = public.mapping_evidence_parse('text', doc -> 'edition'),
        external_issue_id = public.mapping_evidence_parse('text', doc -> 'external_issue_id'),
        verified_on = public.mapping_evidence_parse('text', doc -> 'verified_on'),
        url = public.mapping_evidence_parse('text', doc -> 'url'),
        owner_repair = public.mapping_evidence_parse('text', doc -> 'owner_repair'),
        checked_at = public.mapping_evidence_parse('text', doc -> 'checked_at'),
        local_issue_label = public.mapping_evidence_parse('text', doc -> 'local_issue_label'),
        "date" = public.mapping_evidence_parse('text', doc -> 'date'),
        prior_status_6517 = public.mapping_evidence_parse('text', doc -> 'prior_status_6517'),
        provider_issue_number = public.mapping_evidence_parse('text', doc -> 'provider_issue_number'),
        provider_volume_id = public.mapping_evidence_parse('numeric', doc -> 'provider_volume_id')::NUMERIC,
        updated_at = NOW()
    WHERE id = p_evidence_id;

    FOR entry IN SELECT key, value FROM jsonb_each(doc) LOOP
        IF entry.key ~ '^(repair|precedence_)' THEN
            IF jsonb_typeof(entry.value) = 'object' AND entry.value <> '{}'::JSONB THEN
                FOR note IN SELECT key, value FROM jsonb_each(entry.value) LOOP
                    INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                    VALUES (p_evidence_id, entry.key, note.key, note.value::TEXT);
                END LOOP;
            ELSE
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, entry.key, '', entry.value::TEXT);
            END IF;
            CONTINUE;
        END IF;
        kind := public.mapping_evidence_key_kind(entry.key);
        IF kind IS NULL THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'unparsed', entry.key, entry.value::TEXT);
            unparsed := unparsed + 1;
            CONTINUE;
        END IF;
        IF jsonb_typeof(entry.value) = 'null' THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'null', entry.key, 'null');
            CONTINUE;
        END IF;
        parsed := public.mapping_evidence_parse(kind, entry.value);
        IF parsed IS NULL THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'unparsed', entry.key, entry.value::TEXT);
            unparsed := unparsed + 1;
        ELSIF entry.key = 'method'
              AND public.mapping_evidence_parse('text', doc -> 'match_method') IS NOT NULL
              AND public.mapping_evidence_parse('text', doc -> 'match_method') <> parsed THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'method', 'method', entry.value::TEXT);
        END IF;
    END LOOP;
    RETURN unparsed;
END
$$;

-- The read path: rebuilds the evidence object from the typed tables. Typed
-- columns come back in their canonical JSON type (a digit string id comes
-- back as a number, `method` comes back as `match_method`).
-- PL/pgSQL, not SQL: a schema dump creates functions before tables, and a
-- SQL-language body is checked against its tables when it is created.
CREATE FUNCTION public.mapping_evidence_as_json(p_evidence_id BIGINT) RETURNS JSONB
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    WITH typed AS (
        SELECT jsonb_strip_nulls(jsonb_build_object(
            'source', e.source,
            'match_method', e.match_method,
            'volume_id', e.volume_id,
            'comicvine_volume_id', e.comicvine_volume_id,
            'comicvine_issue_id', e.comicvine_issue_id,
            'issue_label', e.issue_label,
            'issue_number', e.issue_number,
            'thread_id', e.thread_id,
            'thread_title', e.thread_title,
            'title_score', e.title_score,
            'year_compatible', e.year_compatible,
            'verification', e.verification,
            'rich_metadata_ingested', e.rich_metadata_ingested,
            'source_path', e.source_path,
            'source_position', e.source_position,
            'source_row', e.source_row,
            'source_title', e.source_title,
            'source_release_date', to_char(e.source_release_date, 'YYYY-MM-DD'),
            'source_list_id', e.source_list_id,
            'repository', e.repository,
            'revision_sha', e.revision_sha,
            'content_hash', e.content_hash,
            'locg_logical_id', e.locg_logical_id,
            'series_external_id', e.series_external_id,
            'read_via_reprint', e.read_via_reprint,
            'reason', e.reason,
            'prior_pointer', e.prior_pointer,
            'restores_declared_run', e.restores_declared_run,
            'position', e."position"
        )
        || jsonb_build_object(
            'verified', e.verified,
            'approved_by_user', e.approved_by_user,
            'number', e."number",
            'source_url', e.source_url,
            'user_confirmed_read_date', e.user_confirmed_read_date,
            'work', e.work,
            'corrected_at', e.corrected_at,
            'verified_from', e.verified_from,
            'verified_external_issue_url', e.verified_external_issue_url,
            'note', e.note,
            'edition', e.edition,
            'external_issue_id', e.external_issue_id,
            'verified_on', e.verified_on,
            'url', e.url,
            'owner_repair', e.owner_repair,
            'checked_at', e.checked_at,
            'local_issue_label', e.local_issue_label,
            'date', e."date",
            'prior_status_6517', e.prior_status_6517,
            'provider_issue_number', e.provider_issue_number,
            'provider_volume_id', e.provider_volume_id
        )) AS doc
        FROM public.mapping_evidence e
        WHERE e.id = p_evidence_id
    ),
    loose AS (
        SELECT COALESCE(jsonb_object_agg(r.field, r.value::JSONB), '{}'::JSONB) AS doc
        FROM public.mapping_evidence_repairs r
        WHERE r.evidence_id = p_evidence_id
          AND r.repair_tag IN ('null', 'method', 'dangling', 'unparsed')
          AND r.field <> ''
    ),
    notes AS (
        SELECT COALESCE(jsonb_object_agg(tag, note), '{}'::JSONB) AS doc
        FROM (
            SELECT r.repair_tag AS tag,
                   CASE WHEN bool_and(r.field = '') THEN (array_agg(r.value::JSONB))[1]
                        ELSE jsonb_object_agg(r.field, r.value::JSONB)
                   END AS note
            FROM public.mapping_evidence_repairs r
            WHERE r.evidence_id = p_evidence_id
              AND r.repair_tag ~ '^(repair|precedence_)'
            GROUP BY r.repair_tag
        ) grouped
    )
    SELECT typed.doc || loose.doc || notes.doc
    FROM typed, loose, notes
    );
END
$$;

-- Copies one issue identity mapping's evidence. Idempotent.
CREATE FUNCTION public.mapping_evidence_sync_issue_mapping(p_mapping_id INTEGER, p_doc JSONB)
RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    evidence BIGINT;
BEGIN
    INSERT INTO public.mapping_evidence (issue_identity_mapping_id)
    VALUES (p_mapping_id)
    ON CONFLICT (issue_identity_mapping_id) WHERE issue_identity_mapping_id IS NOT NULL
    DO UPDATE SET updated_at = NOW()
    RETURNING id INTO evidence;
    RETURN public.mapping_evidence_write(evidence, p_doc);
END
$$;

CREATE FUNCTION public.mapping_evidence_issue_mapping_trigger() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.mapping_evidence_sync_issue_mapping(NEW.id, NEW.evidence_json::JSONB);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_issue_identity_mappings_evidence
    AFTER INSERT OR UPDATE OF evidence_json ON public.issue_external_identity_mappings
    FOR EACH ROW EXECUTE FUNCTION public.mapping_evidence_issue_mapping_trigger();

-- Backfill. Strict: any value that does not fit stops the migration with a
-- report by key, and nothing is copied.
DO $$
DECLARE
    unparsed_total INTEGER;
    report TEXT;
    copied INTEGER;
    dangling INTEGER;
BEGIN
    PERFORM public.mapping_evidence_sync_issue_mapping(m.id, m.evidence_json::JSONB)
    FROM public.issue_external_identity_mappings m;

    SELECT COALESCE(sum(n), 0), string_agg(field || '=' || n, ', ' ORDER BY field)
    INTO unparsed_total, report
    FROM (
        SELECT r.field, count(*) AS n
        FROM public.mapping_evidence_repairs r
        JOIN public.mapping_evidence e ON e.id = r.evidence_id
        WHERE e.issue_identity_mapping_id IS NOT NULL AND r.repair_tag = 'unparsed'
        GROUP BY r.field
    ) by_key;
    IF unparsed_total > 0 THEN
        RAISE EXCEPTION 'public.mapping_evidence backfill: values that do not fit, by key: %', report;
    END IF;

    SELECT count(*) INTO copied
    FROM public.mapping_evidence WHERE issue_identity_mapping_id IS NOT NULL;
    SELECT count(*) INTO dangling
    FROM public.mapping_evidence_repairs WHERE repair_tag = 'dangling';
    RAISE NOTICE 'public.mapping_evidence backfill: % issue mapping rows copied, % dangling thread ids kept as repairs',
        copied, dangling;
END
$$;
