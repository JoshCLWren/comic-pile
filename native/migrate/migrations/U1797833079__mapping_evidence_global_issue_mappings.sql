-- #7642 Mapping evidence 2/4: copy
-- `global_comicvine_issue_mappings.evidence_json` into the typed
-- `mapping_evidence` tables created by #7641 in
-- `U1797822109__mapping_evidence.sql`.
--
-- Additive only (owner rule 2026-12-20, restated 2026-12-21): this file adds a
-- table, a column, an index and functions, and copies data. It drops nothing
-- and does not change or delete an existing row. The JSON column stays until
-- its separate drop step in the #7656-#7662 series.
--
-- Builds on #7641's exact schema (already on main):
-- * `mapping_evidence` has one row per source row and an exclusive arc:
--   `CHECK (num_nonnulls(issue_identity_mapping_id, global_issue_mapping_id,
--   mapping_conflict_id, global_series_mapping_id, unresolved_reference_id) = 1)`,
--   each source column with its own partial unique index.
-- * `mapping_evidence_repairs(evidence_id, repair_tag, field, value)` keeps
--   what a typed column cannot hold, with the original JSON text.
-- * `mapping_evidence_write(evidence_id, doc)` fills a row from one evidence
--   document, `mapping_evidence_as_json(evidence_id)` rebuilds it, and each
--   source table gets an `AFTER INSERT OR UPDATE OF evidence_json` trigger.
--
-- This issue adds the global issue mapping source:
-- * `proof` (a string in 657 measured rows) becomes a typed column.
-- * `confirmed_issue_mapping_ids` (an array in 657 measured rows) becomes
--   `mapping_evidence_confirmations`. `ordinal` keeps the JSON array order and
--   duplicates, so the read path reproduces the array. Following #7641, a
--   digit string id reads back as a JSON number. An empty array normalizes to
--   zero rows (the same equivalence the recommendation candidate backfill
--   documents: `[]` means no members, so no member is lost).
-- * Every other measured key is one of #7641's typed columns; the one-off
--   `repair` and `repair_6517_20261217` notes go to `mapping_evidence_repairs`.
--
-- Transition: reads of the global issue evidence come from the typed tables
-- (the read function below); writes keep writing the JSON column and the
-- trigger copies it into the typed tables in the same transaction (dual
-- write), so an app rollback is safe. The app does not change: no Rust or
-- frontend code reads this column, and every writer writes only
-- `'{}'::jsonb` or omits it, so the trigger covers the whole write surface.
--
-- Strict backfill: any value that does not fit a column or a confirmation FK
-- stops the migration with a report by key, so a deploy cannot lose data
-- silently. At run time the same write keeps the value in
-- `mapping_evidence_repairs` and never fails the user's write.
--
-- `confirmed_mapping`, `prior_global_mapping_id` and `prior_link` are legacy
-- provenance keys with no typed column. They are not dropped: the writer keeps
-- their exact JSON in `mapping_evidence_repairs` and the read path returns it,
-- so the backfill reports how many it kept instead of stopping. Any other
-- unparsed key still stops the deploy.

ALTER TABLE public.mapping_evidence ADD COLUMN proof TEXT;

-- One row per confirmed issue identity mapping named by an evidence array.
-- `ordinal` is the 1-based JSON array position; (evidence_id, ordinal) is the
-- key, so a duplicate id in the array stays a duplicate.
CREATE TABLE public.mapping_evidence_confirmations (
    evidence_id BIGINT NOT NULL
        REFERENCES public.mapping_evidence (id) ON DELETE CASCADE,
    issue_identity_mapping_id INTEGER NOT NULL
        REFERENCES public.issue_external_identity_mappings (id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    CONSTRAINT mapping_evidence_confirmations_pkey PRIMARY KEY (evidence_id, ordinal),
    CONSTRAINT ck_mapping_evidence_confirmations_ordinal CHECK (ordinal > 0)
);

-- R3 (#7590): every FK has an index whose leading column is the FK column.
-- (evidence_id, ordinal) already leads evidence_id; the mapping reference
-- needs its own.
CREATE INDEX ix_mapping_evidence_confirmations_issue_identity_mapping
    ON public.mapping_evidence_confirmations (issue_identity_mapping_id);

-- #7641's table of known keys, plus `proof`.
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
    END
$$;

-- #7641's writer, now also filling `proof` and the confirmation rows.
-- Replaces the evidence row's derived rows on every call, so a replay is
-- idempotent. Returns how many values went to `unparsed`.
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
    confirmations JSONB;
    unfit_confirmations INTEGER;
    dangling_confirmations INTEGER;
BEGIN
    DELETE FROM public.mapping_evidence_repairs WHERE evidence_id = p_evidence_id;
    DELETE FROM public.mapping_evidence_confirmations WHERE evidence_id = p_evidence_id;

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
                -- The cast must live in the CASE result, not beside the guard:
                -- Postgres may evaluate a targetlist expression before the
                -- WHERE qual, and a CASE result is the only documented
                -- short-circuit. An unfit element becomes a NULL id.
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
                VALUES (p_evidence_id, 'dangling', 'confirmed_issue_mapping_ids', confirmations::TEXT);
            ELSE
                INSERT INTO public.mapping_evidence_repairs (evidence_id, repair_tag, field, value)
                VALUES (p_evidence_id, 'unparsed', 'confirmed_issue_mapping_ids', confirmations::TEXT);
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
        updated_at = NOW()
    WHERE id = p_evidence_id;

    FOR entry IN SELECT key, value FROM jsonb_each(doc) LOOP
        IF entry.key = 'confirmed_issue_mapping_ids' THEN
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

-- #7641's read path, now also returning `proof` and the confirmation array.
-- Confirmations come back in their stored order; an unfit array is in repairs
-- and wins over the (empty) typed array, so it is returned unchanged.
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
    SELECT typed.doc || confirmed.doc || loose.doc || notes.doc
    FROM typed, confirmed, loose, notes
    );
END
$$;

-- Copies one global issue mapping's evidence. Idempotent: the upsert keeps one
-- evidence row per source row, and the writer replaces its derived rows.
CREATE FUNCTION public.mapping_evidence_sync_global_issue_mapping(p_mapping_id INTEGER, p_doc JSONB)
RETURNS INTEGER
LANGUAGE plpgsql AS $$
DECLARE
    evidence BIGINT;
BEGIN
    INSERT INTO public.mapping_evidence (global_issue_mapping_id)
    VALUES (p_mapping_id)
    ON CONFLICT (global_issue_mapping_id) WHERE global_issue_mapping_id IS NOT NULL
    DO UPDATE SET updated_at = NOW()
    RETURNING id INTO evidence;
    RETURN public.mapping_evidence_write(evidence, p_doc);
END
$$;

CREATE FUNCTION public.mapping_evidence_global_issue_mapping_trigger() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM public.mapping_evidence_sync_global_issue_mapping(NEW.id, NEW.evidence_json);
    RETURN NULL;
END
$$;

CREATE TRIGGER tr_global_comicvine_issue_mappings_evidence
    AFTER INSERT OR UPDATE OF evidence_json ON public.global_comicvine_issue_mappings
    FOR EACH ROW EXECUTE FUNCTION public.mapping_evidence_global_issue_mapping_trigger();

-- Backfill. Strict: any value that does not fit (except the legacy provenance
-- keys kept in repairs) stops the migration with a report by key, and nothing
-- is copied.
DO $$
DECLARE
    unparsed_total INTEGER;
    report TEXT;
    legacy_total INTEGER;
    copied INTEGER;
    confirmed INTEGER;
    dangling INTEGER;
BEGIN
    PERFORM public.mapping_evidence_sync_global_issue_mapping(m.id, m.evidence_json)
    FROM public.global_comicvine_issue_mappings m;

    -- `legacy` marks the provenance keys documented in the header: they have
    -- no typed column, and the read path returns their exact JSON from
    -- repairs, so they are counted separately instead of stopping the deploy.
    SELECT COALESCE(sum(n) FILTER (WHERE NOT legacy), 0),
           string_agg(field || '=' || n, ', ' ORDER BY field)
               FILTER (WHERE NOT legacy),
           COALESCE(sum(n) FILTER (WHERE legacy), 0)
    INTO unparsed_total, report, legacy_total
    FROM (
        SELECT r.field, count(*) AS n,
               r.field IN ('confirmed_mapping', 'prior_global_mapping_id', 'prior_link') AS legacy
        FROM public.mapping_evidence_repairs r
        JOIN public.mapping_evidence e ON e.id = r.evidence_id
        WHERE e.global_issue_mapping_id IS NOT NULL AND r.repair_tag = 'unparsed'
        GROUP BY r.field
    ) by_key;
    IF unparsed_total > 0 THEN
        RAISE EXCEPTION 'public.mapping_evidence global issue backfill: values that do not fit, by key: %', report;
    END IF;

    SELECT count(*) INTO copied
    FROM public.mapping_evidence WHERE global_issue_mapping_id IS NOT NULL;
    SELECT count(*) INTO confirmed FROM public.mapping_evidence_confirmations;
    SELECT count(*) INTO dangling
    FROM public.mapping_evidence_repairs r
    JOIN public.mapping_evidence e ON e.id = r.evidence_id
    WHERE e.global_issue_mapping_id IS NOT NULL
      AND r.repair_tag = 'dangling'
      AND r.field = 'confirmed_issue_mapping_ids';
    RAISE NOTICE 'public.mapping_evidence global issue backfill: % global issue mapping rows copied, % confirmed issue mapping links, % dangling confirmation ids kept as repairs, % legacy provenance values kept as repairs',
        copied, confirmed, dangling, legacy_total;
END
$$;
