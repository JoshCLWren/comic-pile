-- #7644 Mapping evidence 4/4: move
-- `global_comicvine_series_mappings.evidence_json` and
-- `global_cbl_definition_unresolved_references.evidence_json` into the typed
-- `mapping_evidence` tables created by #7641 and extended by #7642.
--
-- Additive only (owner rule 2026-12-20): this file adds nullable columns,
-- tables, indexes, functions and triggers, and copies data. It drops nothing,
-- changes no pre-existing column and deletes no row. Both old JSON columns
-- keep their exact values and are still written, so rolling the app back is
-- safe. The drop step is #7658.
--
-- Shape: one `mapping_evidence` row per source row, with
-- `global_series_mapping_id` or `unresolved_reference_id` set (the #7641
-- exclusive-arc columns and unique partial indexes).
--   * Series mappings: measured production keys are `source`, `checked_at`,
--     `url`, `owner_repair` (all #7641 typed columns), the one-off
--     `repair_6517_20261217` note (array, object and string variants; kept
--     verbatim in `mapping_evidence_repairs`), and
--     `confirmed_series_mapping_ids` (an array of series mapping ids; it
--     becomes `mapping_evidence_series_confirmations`, with `ordinal` keeping
--     array order and duplicates).
--   * Unresolved CBL references: the table is empty in production; the shape
--     comes from its two writers (`source_adoption.rs`, `participation.rs`):
--     `source`, `reason` (already #7641 typed columns), plus `scope`,
--     `cbl_source_entry_id`, `cbl_source_list_id`, `definition_entry_id`,
--     `definition_issue_id` and `external_issue_identity_id`, which get typed
--     columns here. The six id keys are real foreign keys with leading
--     indexes; a missing parent stays in `mapping_evidence_repairs` as
--     `dangling`, so a historical reference is never lost. `scope` is CHECKed
--     to its only writer value, `adopter_participation`.
--
-- Reads of the unresolved references come from the typed tables
-- (`mapping_evidence` + `mapping_evidence_as_json`); writes keep writing the
-- JSON column and the AFTER INSERT OR UPDATE OF evidence_json triggers copy
-- it into the typed tables in the same transaction (dual write). No Rust code
-- reads the series mapping evidence column. The strict backfill RAISEs on any
-- value that does not fit (except dangling ids and repair notes, which are
-- preserved and counted), so a deploy cannot lose data silently.

ALTER TABLE public.mapping_evidence
    ADD COLUMN IF NOT EXISTS scope TEXT,
    ADD COLUMN IF NOT EXISTS cbl_source_entry_id INTEGER
        REFERENCES public.cbl_source_entries (id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS cbl_source_list_id INTEGER
        REFERENCES public.cbl_source_lists (id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS definition_entry_id INTEGER
        REFERENCES public.global_cbl_definition_entries (id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS definition_issue_id INTEGER
        REFERENCES public.issues (id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS external_issue_identity_id INTEGER
        REFERENCES public.external_identities (id) ON DELETE SET NULL,
    ADD CONSTRAINT ck_mapping_evidence_scope CHECK (
        scope IS NULL OR scope IN ('adopter_participation')
    );

-- Every new FK has a leading index (ADR R3).
CREATE INDEX IF NOT EXISTS ix_mapping_evidence_cbl_source_entry
    ON public.mapping_evidence (cbl_source_entry_id)
    WHERE cbl_source_entry_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_mapping_evidence_cbl_source_list
    ON public.mapping_evidence (cbl_source_list_id)
    WHERE cbl_source_list_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_mapping_evidence_definition_entry
    ON public.mapping_evidence (definition_entry_id)
    WHERE definition_entry_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_mapping_evidence_definition_issue
    ON public.mapping_evidence (definition_issue_id)
    WHERE definition_issue_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_mapping_evidence_external_issue_identity
    ON public.mapping_evidence (external_issue_identity_id)
    WHERE external_issue_identity_id IS NOT NULL;

-- One row per confirmed series mapping id named by an evidence array.
-- `ordinal` is the 1-based JSON array position; (evidence_id, ordinal) is the
-- key, so a duplicate id in the array stays a duplicate.
CREATE TABLE public.mapping_evidence_series_confirmations (
    evidence_id BIGINT NOT NULL
        REFERENCES public.mapping_evidence (id) ON DELETE CASCADE,
    global_series_mapping_id INTEGER NOT NULL
        REFERENCES public.global_comicvine_series_mappings (id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    CONSTRAINT mapping_evidence_series_confirmations_pkey
        PRIMARY KEY (evidence_id, ordinal),
    CONSTRAINT ck_mapping_evidence_series_confirmations_ordinal CHECK (ordinal > 0)
);

CREATE INDEX ix_mapping_evidence_series_confirmations_series_mapping
    ON public.mapping_evidence_series_confirmations (global_series_mapping_id);

-- #7641/#7642's known keys, plus the unresolved reference keys and `scope`.
CREATE OR REPLACE FUNCTION public.mapping_evidence_key_kind(p_key TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE p_key
        WHEN 'source' THEN 'text'
        WHEN 'match_method' THEN 'text'
        WHEN 'method' THEN 'text'
        WHEN 'proof' THEN 'text'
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
        WHEN 'scope' THEN 'scope'
        WHEN 'cbl_source_entry_id' THEN 'int'
        WHEN 'cbl_source_list_id' THEN 'int'
        WHEN 'definition_entry_id' THEN 'int'
        WHEN 'definition_issue_id' THEN 'int'
        WHEN 'external_issue_identity_id' THEN 'int'
    END
$$;

-- The parse helper, plus the enumerated `scope` kind.
CREATE OR REPLACE FUNCTION public.mapping_evidence_parse(p_kind TEXT, p_value JSONB) RETURNS TEXT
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
    ELSIF p_kind = 'scope' THEN
        IF value_type = 'string' AND raw = 'adopter_participation' THEN
            RETURN raw;
        END IF;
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

-- #7641/#7642's writer, now filling the unresolved reference keys and the
-- series confirmations. Replaces the evidence row's derived rows on every
-- call, so a replay is idempotent. Returns how many values went to `unparsed`.
CREATE OR REPLACE FUNCTION public.mapping_evidence_write(p_evidence_id BIGINT, p_doc JSONB) RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    doc JSONB := CASE WHEN jsonb_typeof(p_doc) = 'object' THEN p_doc ELSE '{}'::JSONB END;
    entry RECORD;
    note RECORD;
    kind TEXT;
    parsed TEXT;
    unparsed INTEGER := 0;
    thread_text TEXT;
    definition_entry_text TEXT;
    definition_issue_text TEXT;
    external_issue_identity_text TEXT;
    cbl_source_entry_text TEXT;
    cbl_source_list_text TEXT;
    confirmations JSONB;
    unfit_confirmations INTEGER;
    dangling_confirmations INTEGER;
    series_confirmations JSONB;
    unfit_series_confirmations INTEGER;
    dangling_series_confirmations INTEGER;
BEGIN
    DELETE FROM public.mapping_evidence_repairs WHERE evidence_id = p_evidence_id;
    DELETE FROM public.mapping_evidence_confirmations WHERE evidence_id = p_evidence_id;
    DELETE FROM public.mapping_evidence_series_confirmations WHERE evidence_id = p_evidence_id;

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

    definition_entry_text := public.mapping_evidence_parse('int', doc -> 'definition_entry_id');
    IF definition_entry_text IS NOT NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.global_cbl_definition_entries
           WHERE id = definition_entry_text::INTEGER
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'definition_entry_id',
                (doc -> 'definition_entry_id')::TEXT);
        definition_entry_text := NULL;
    END IF;

    definition_issue_text := public.mapping_evidence_parse('int', doc -> 'definition_issue_id');
    IF definition_issue_text IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = definition_issue_text::INTEGER) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'definition_issue_id',
                (doc -> 'definition_issue_id')::TEXT);
        definition_issue_text := NULL;
    END IF;

    external_issue_identity_text :=
        public.mapping_evidence_parse('int', doc -> 'external_issue_identity_id');
    IF external_issue_identity_text IS NOT NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.external_identities WHERE id = external_issue_identity_text::INTEGER
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'external_issue_identity_id',
                (doc -> 'external_issue_identity_id')::TEXT);
        external_issue_identity_text := NULL;
    END IF;

    cbl_source_entry_text := public.mapping_evidence_parse('int', doc -> 'cbl_source_entry_id');
    IF cbl_source_entry_text IS NOT NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.cbl_source_entries WHERE id = cbl_source_entry_text::INTEGER
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'cbl_source_entry_id',
                (doc -> 'cbl_source_entry_id')::TEXT);
        cbl_source_entry_text := NULL;
    END IF;

    cbl_source_list_text := public.mapping_evidence_parse('int', doc -> 'cbl_source_list_id');
    IF cbl_source_list_text IS NOT NULL
       AND NOT EXISTS (
           SELECT 1 FROM public.cbl_source_lists WHERE id = cbl_source_list_text::INTEGER
       ) THEN
        INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
        VALUES (p_evidence_id, 'dangling', 'cbl_source_list_id',
                (doc -> 'cbl_source_list_id')::TEXT);
        cbl_source_list_text := NULL;
    END IF;

    -- confirmed_issue_mapping_ids: an array of issue_external_identity_mappings
    -- ids. A non-integer element stays in repairs as `unparsed`; an integer id
    -- with no mapping stays as `dangling` (as a thread_id does above). Either
    -- way the read path still returns exactly what was written and the user's
    -- write never fails.
    confirmations := doc -> 'confirmed_issue_mapping_ids';
    IF confirmations IS NOT NULL THEN
        IF jsonb_typeof(confirmations) = 'null' THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'null', 'confirmed_issue_mapping_ids', 'null');
        ELSIF jsonb_typeof(confirmations) <> 'array' THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'unparsed', 'confirmed_issue_mapping_ids', confirmations::TEXT);
            unparsed := unparsed + 1;
        ELSE
            SELECT count(*) FILTER (WHERE parsed_element.id IS NULL),
                   count(*) FILTER (
                       WHERE parsed_element.id IS NOT NULL
                         AND NOT EXISTS (
                             SELECT 1 FROM public.issue_external_identity_mappings m
                             WHERE m.id = parsed_element.id
                         )
                   )
            INTO unfit_confirmations, dangling_confirmations
            FROM jsonb_array_elements(confirmations) AS element(value)
            LEFT JOIN LATERAL (
                SELECT CASE
                    WHEN jsonb_typeof(element.value) IN ('number', 'string')
                      AND pg_input_is_valid(element.value #>> '{}', 'integer')
                    THEN (element.value #>> '{}')::INTEGER
                END AS id
            ) parsed_element ON TRUE;
            IF unfit_confirmations = 0 AND dangling_confirmations = 0 THEN
                INSERT INTO public.mapping_evidence_confirmations
                    (evidence_id, issue_identity_mapping_id, ordinal)
                SELECT p_evidence_id, (element.value #>> '{}')::INTEGER,
                       element.ordinality::INTEGER
                FROM jsonb_array_elements(confirmations)
                     WITH ORDINALITY AS element(value, ordinality);
            ELSIF unfit_confirmations = 0 THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, 'dangling', 'confirmed_issue_mapping_ids',
                        confirmations::TEXT);
            ELSE
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, 'unparsed', 'confirmed_issue_mapping_ids',
                        confirmations::TEXT);
                unparsed := unparsed + 1;
            END IF;
        END IF;
    END IF;

    -- confirmed_series_mapping_ids: same contract, against
    -- global_comicvine_series_mappings ids.
    series_confirmations := doc -> 'confirmed_series_mapping_ids';
    IF series_confirmations IS NOT NULL THEN
        IF jsonb_typeof(series_confirmations) = 'null' THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'null', 'confirmed_series_mapping_ids', 'null');
        ELSIF jsonb_typeof(series_confirmations) <> 'array' THEN
            INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
            VALUES (p_evidence_id, 'unparsed', 'confirmed_series_mapping_ids',
                    series_confirmations::TEXT);
            unparsed := unparsed + 1;
        ELSE
            SELECT count(*) FILTER (WHERE parsed_element.id IS NULL),
                   count(*) FILTER (
                       WHERE parsed_element.id IS NOT NULL
                         AND NOT EXISTS (
                             SELECT 1 FROM public.global_comicvine_series_mappings m
                             WHERE m.id = parsed_element.id
                         )
                   )
            INTO unfit_series_confirmations, dangling_series_confirmations
            FROM jsonb_array_elements(series_confirmations) AS element(value)
            LEFT JOIN LATERAL (
                SELECT CASE
                    WHEN jsonb_typeof(element.value) IN ('number', 'string')
                      AND pg_input_is_valid(element.value #>> '{}', 'integer')
                    THEN (element.value #>> '{}')::INTEGER
                END AS id
            ) parsed_element ON TRUE;
            IF unfit_series_confirmations = 0 AND dangling_series_confirmations = 0 THEN
                INSERT INTO public.mapping_evidence_series_confirmations
                    (evidence_id, global_series_mapping_id, ordinal)
                SELECT p_evidence_id, (element.value #>> '{}')::INTEGER,
                       element.ordinality::INTEGER
                FROM jsonb_array_elements(series_confirmations)
                     WITH ORDINALITY AS element(value, ordinality);
            ELSIF unfit_series_confirmations = 0 THEN
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, 'dangling', 'confirmed_series_mapping_ids',
                        series_confirmations::TEXT);
            ELSE
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, 'unparsed', 'confirmed_series_mapping_ids',
                        series_confirmations::TEXT);
                unparsed := unparsed + 1;
            END IF;
        END IF;
    END IF;

    UPDATE public.mapping_evidence SET
        source = public.mapping_evidence_parse('text', doc -> 'source'),
        match_method = COALESCE(
            public.mapping_evidence_parse('text', doc -> 'match_method'),
            public.mapping_evidence_parse('text', doc -> 'method')
        ),
        proof = public.mapping_evidence_parse('text', doc -> 'proof'),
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
        scope = public.mapping_evidence_parse('scope', doc -> 'scope'),
        cbl_source_entry_id = cbl_source_entry_text::INTEGER,
        cbl_source_list_id = cbl_source_list_text::INTEGER,
        definition_entry_id = definition_entry_text::INTEGER,
        definition_issue_id = definition_issue_text::INTEGER,
        external_issue_identity_id = external_issue_identity_text::INTEGER,
        updated_at = NOW()
    WHERE id = p_evidence_id;

    FOR entry IN SELECT key, value FROM jsonb_each(doc) LOOP
        IF entry.key IN ('confirmed_issue_mapping_ids', 'confirmed_series_mapping_ids') THEN
            CONTINUE;
        END IF;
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

-- #7641/#7642's read path, now also returning the unresolved reference keys
-- and the series confirmation array. Confirmations come back in their stored
-- order; an unfit array is in repairs and wins over the (empty) typed array,
-- so it is returned unchanged. A whole document that is not an object (JSON
-- null, a scalar or an array) is stored verbatim under `unparsed`/'' and is
-- returned verbatim; it must not read back as `{}`.
CREATE OR REPLACE FUNCTION public.mapping_evidence_as_json(p_evidence_id BIGINT) RETURNS JSONB
LANGUAGE plpgsql STABLE AS $$
BEGIN
    RETURN (
    WITH typed AS (
        SELECT jsonb_strip_nulls(jsonb_build_object(
            'source', e.source,
            'match_method', e.match_method,
            'proof', e.proof,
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
            'position', e."position",
            'scope', e.scope,
            'cbl_source_entry_id', e.cbl_source_entry_id,
            'cbl_source_list_id', e.cbl_source_list_id,
            'definition_entry_id', e.definition_entry_id,
            'definition_issue_id', e.definition_issue_id,
            'external_issue_identity_id', e.external_issue_identity_id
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
    confirmed AS (
        SELECT CASE
            WHEN count(*) = 0 THEN '{}'::JSONB
            ELSE jsonb_build_object(
                'confirmed_issue_mapping_ids',
                jsonb_agg(c.issue_identity_mapping_id ORDER BY c.ordinal)
            )
        END AS doc
        FROM public.mapping_evidence_confirmations c
        WHERE c.evidence_id = p_evidence_id
    ),
    series_confirmed AS (
        SELECT CASE
            WHEN count(*) = 0 THEN '{}'::JSONB
            ELSE jsonb_build_object(
                'confirmed_series_mapping_ids',
                jsonb_agg(c.global_series_mapping_id ORDER BY c.ordinal)
            )
        END AS doc
        FROM public.mapping_evidence_series_confirmations c
        WHERE c.evidence_id = p_evidence_id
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
    ),
    -- The whole document, when it was not an object: the writer keeps it
    -- verbatim in one `unparsed` row with field ''. It takes precedence; the
    -- typed and loose parts are empty in that case.
    document AS (
        SELECT (array_agg(r.value::JSONB))[1] AS doc
        FROM public.mapping_evidence_repairs r
        WHERE r.evidence_id = p_evidence_id
          AND r.repair_tag = 'unparsed'
          AND r.field = ''
    )
    SELECT COALESCE(
        document.doc,
        typed.doc || confirmed.doc || series_confirmed.doc || loose.doc || notes.doc
    )
    FROM typed, confirmed, series_confirmed, loose, notes, document
    );
END
$$;

-- Copies one global series mapping's evidence. Idempotent.
CREATE FUNCTION public.mapping_evidence_sync_global_series_mapping(
    p_mapping_id INTEGER,
    p_doc JSONB
) RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    evidence BIGINT;
BEGIN
    INSERT INTO public.mapping_evidence (global_series_mapping_id)
    VALUES (p_mapping_id)
    ON CONFLICT (global_series_mapping_id) WHERE global_series_mapping_id IS NOT NULL
    DO UPDATE SET updated_at = NOW()
    RETURNING id INTO evidence;
    RETURN public.mapping_evidence_write(evidence, p_doc);
END
$$;

CREATE FUNCTION public.mapping_evidence_global_series_mapping_trigger() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.mapping_evidence_sync_global_series_mapping(NEW.id, NEW.evidence_json);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_global_comicvine_series_mappings_evidence
    AFTER INSERT OR UPDATE OF evidence_json ON public.global_comicvine_series_mappings
    FOR EACH ROW EXECUTE FUNCTION public.mapping_evidence_global_series_mapping_trigger();

-- Copies one unresolved CBL reference's evidence. Idempotent.
CREATE FUNCTION public.mapping_evidence_sync_unresolved_reference(
    p_reference_id INTEGER,
    p_doc JSONB
) RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    evidence BIGINT;
BEGIN
    INSERT INTO public.mapping_evidence (unresolved_reference_id)
    VALUES (p_reference_id)
    ON CONFLICT (unresolved_reference_id) WHERE unresolved_reference_id IS NOT NULL
    DO UPDATE SET updated_at = NOW()
    RETURNING id INTO evidence;
    RETURN public.mapping_evidence_write(evidence, p_doc);
END
$$;

CREATE FUNCTION public.mapping_evidence_unresolved_reference_trigger() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.mapping_evidence_sync_unresolved_reference(NEW.id, NEW.evidence_json);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_global_cbl_definition_unresolved_references_evidence
    AFTER INSERT OR UPDATE OF evidence_json ON public.global_cbl_definition_unresolved_references
    FOR EACH ROW EXECUTE FUNCTION public.mapping_evidence_unresolved_reference_trigger();

-- Backfill. Strict: any value that does not fit (except dangling ids, repair
-- notes and a whole non-object document, which are preserved and read back)
-- stops the migration with a report by key, and the migration transaction
-- copies nothing. A round-trip guard then compares every source document with
-- what the read path rebuilds: #7658 later drops the originals, so this is the
-- check that protects them.
DO $$
DECLARE
    unparsed_total INTEGER;
    report TEXT;
    round_trip_report TEXT;
    series_copied INTEGER;
    series_confirmed INTEGER;
    series_repairs INTEGER;
    unresolved_copied INTEGER;
    dangling INTEGER;
BEGIN
    PERFORM public.mapping_evidence_sync_global_series_mapping(m.id, m.evidence_json)
    FROM public.global_comicvine_series_mappings m;

    PERFORM public.mapping_evidence_sync_unresolved_reference(r.id, r.evidence_json)
    FROM public.global_cbl_definition_unresolved_references r;

    SELECT COALESCE(sum(n), 0),
           string_agg(field || '=' || n, ', ' ORDER BY field)
    INTO unparsed_total, report
    FROM (
        SELECT r.field, count(*) AS n
        FROM public.mapping_evidence_repairs r
        JOIN public.mapping_evidence e ON e.id = r.evidence_id
        WHERE (e.global_series_mapping_id IS NOT NULL
               OR e.unresolved_reference_id IS NOT NULL)
          AND r.repair_tag = 'unparsed'
          -- field '' is a whole non-object document, kept verbatim and
          -- checked by the round-trip guard below.
          AND r.field <> ''
        GROUP BY r.field
    ) by_key;
    IF unparsed_total > 0 THEN
        RAISE EXCEPTION 'public.mapping_evidence series and unresolved backfill: values that do not fit, by key: %', report;
    END IF;

    -- Round-trip guard. Every source row must have its typed row, and every
    -- source key must read back unchanged or in its documented typed form:
    -- a digit string id as a number, a number or boolean in a text column as
    -- text, a date as YYYY-MM-DD, `method` merged into `match_method`, and an
    -- empty confirmation array as no rows. A repair note, a dangling id, a
    -- value that does not fit, and a whole non-object document read back
    -- exactly.
    WITH copied AS (
        SELECT 'series mapping' AS kind, m.id AS source_id,
               m.evidence_json AS doc,
               public.mapping_evidence_as_json(e.id) AS rebuilt,
               e.id AS evidence_id
        FROM public.global_comicvine_series_mappings m
        LEFT JOIN public.mapping_evidence e ON e.global_series_mapping_id = m.id
        UNION ALL
        SELECT 'unresolved reference', r.id, r.evidence_json,
               public.mapping_evidence_as_json(e.id), e.id
        FROM public.global_cbl_definition_unresolved_references r
        LEFT JOIN public.mapping_evidence e ON e.unresolved_reference_id = r.id
    ),
    entries AS (
        SELECT copied.kind, copied.source_id, copied.doc, copied.rebuilt,
               element.key, element.value,
               CASE
                   WHEN element.key = 'method'
                        AND (public.mapping_evidence_parse('text', copied.doc -> 'match_method') IS NULL
                             OR public.mapping_evidence_parse('text', copied.doc -> 'match_method')
                                = public.mapping_evidence_parse('text', element.value))
                   THEN 'match_method'
                   ELSE element.key
               END AS expected_key
        FROM copied
        CROSS JOIN LATERAL jsonb_each(
            CASE WHEN jsonb_typeof(copied.doc) = 'object'
                 THEN copied.doc ELSE '{}'::JSONB END
        ) AS element
        WHERE copied.evidence_id IS NOT NULL
    ),
    problems AS (
        SELECT format('%s %s has no evidence row', kind, source_id) AS problem
        FROM copied
        WHERE evidence_id IS NULL
        UNION ALL
        SELECT format('%s %s key %s: %s -> %s', kind, source_id, key,
                      value, rebuilt -> expected_key)
        FROM entries
        WHERE rebuilt -> expected_key IS DISTINCT FROM value
          AND rebuilt -> expected_key IS DISTINCT FROM
              CASE
                  WHEN key IN ('confirmed_issue_mapping_ids', 'confirmed_series_mapping_ids')
                       AND jsonb_typeof(value) = 'array'
                       AND jsonb_array_length(value) > 0
                       AND NOT EXISTS (
                           SELECT 1
                           FROM jsonb_array_elements(entries.value) AS item(value)
                           WHERE jsonb_typeof(item.value) NOT IN ('number', 'string')
                              OR NOT pg_input_is_valid(item.value #>> '{}', 'integer')
                       )
                  THEN (
                      SELECT jsonb_agg((item.value #>> '{}')::INTEGER ORDER BY item.ordinality)
                      FROM jsonb_array_elements(entries.value)
                           WITH ORDINALITY AS item(value, ordinality)
                  )
                  ELSE COALESCE(
                      CASE public.mapping_evidence_key_kind(key)
                          WHEN 'text' THEN to_jsonb(public.mapping_evidence_parse('text', value))
                          WHEN 'bigint' THEN to_jsonb(public.mapping_evidence_parse('bigint', value)::BIGINT)
                          WHEN 'int' THEN to_jsonb(public.mapping_evidence_parse('int', value)::INTEGER)
                          WHEN 'numeric' THEN to_jsonb(public.mapping_evidence_parse('numeric', value)::NUMERIC)
                          WHEN 'bool' THEN to_jsonb(public.mapping_evidence_parse('bool', value)::BOOLEAN)
                          WHEN 'date' THEN to_jsonb(public.mapping_evidence_parse('date', value))
                          WHEN 'scope' THEN to_jsonb(public.mapping_evidence_parse('scope', value))
                      END,
                      value
                  )
              END
          AND NOT (
              key IN ('confirmed_issue_mapping_ids', 'confirmed_series_mapping_ids')
              AND value = '[]'::JSONB
              AND rebuilt -> key IS NULL
          )
        UNION ALL
        SELECT format('%s %s document: %s -> %s', kind, source_id, doc, rebuilt)
        FROM copied
        WHERE evidence_id IS NOT NULL
          AND jsonb_typeof(doc) IS DISTINCT FROM 'object'
          AND rebuilt IS DISTINCT FROM doc
    )
    SELECT string_agg(problem, '; ' ORDER BY problem) INTO round_trip_report
    FROM problems;
    IF round_trip_report IS NOT NULL THEN
        RAISE EXCEPTION 'public.mapping_evidence series and unresolved backfill: the source does not round-trip: %', round_trip_report;
    END IF;

    SELECT count(*) INTO series_copied
    FROM public.mapping_evidence WHERE global_series_mapping_id IS NOT NULL;
    SELECT count(*) INTO series_confirmed
    FROM public.mapping_evidence_series_confirmations;
    SELECT count(*) INTO series_repairs
    FROM public.mapping_evidence_repairs r
    JOIN public.mapping_evidence e ON e.id = r.evidence_id
    WHERE e.global_series_mapping_id IS NOT NULL
      AND r.repair_tag ~ '^(repair|precedence_)';
    SELECT count(*) INTO unresolved_copied
    FROM public.mapping_evidence WHERE unresolved_reference_id IS NOT NULL;
    SELECT count(*) INTO dangling
    FROM public.mapping_evidence_repairs r
    JOIN public.mapping_evidence e ON e.id = r.evidence_id
    WHERE (e.global_series_mapping_id IS NOT NULL
           OR e.unresolved_reference_id IS NOT NULL)
      AND r.repair_tag = 'dangling';
    RAISE NOTICE 'public.mapping_evidence series and unresolved backfill: % series mapping rows copied, % series confirmations, % series repair notes, % unresolved reference rows copied, % dangling ids kept as repairs',
        series_copied, series_confirmed, series_repairs, unresolved_copied, dangling;
END
$$;
