-- #6517 (child of #6201): transactional, repeatable backfill from the
-- per-user ComicVine mapping tables into the global mapping tables created by
-- V14. User 1 confirmed mappings win over conflicting other-user evidence;
-- nonconfirmed user 1 evidence never displaces a valid confirmed mapping;
-- nonconflicting other-user confirmations are retained; conflicting user 1
-- confirmations or ambiguous equivalence are recorded as conflicts with
-- evidence while the existing effective mapping is preserved. No provider
-- re-fetch, no blanket remap, no change to personal rows.
--
-- Winners are selected per external identity, not per edition (#6570): one
-- external identity can back several editions (two threads titled 'Batman'
-- and 'Batman (2011)' mapped to the same ComicVine volume), and the global
-- tables are unique on identity_key / external_identity_id, so an edition-keyed
-- winner set would insert the same identity twice and abort the migration.
-- The winner's primary edition is the highest-precedence edition of its
-- identity under the rules below; V16 records the losing editions' confirmed
-- evidence as conflicts against the winning mapping.

-- Helper functions mirroring comicvine_global_identity.rs edition-key rules.
CREATE OR REPLACE FUNCTION public.normalize_comicvine_title(value text) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    lowered text;
    tokens text[];
    out_tokens text[] := '{}';
    i int;
    j int;
    run text := '';
    run_len int := 0;
BEGIN
    IF value IS NULL THEN RETURN ''; END IF;
    lowered := lower(regexp_replace(value, '&', ' and ', 'g'));
    lowered := regexp_replace(lowered, '[^[:alnum:]]+', ' ', 'g');
    lowered := regexp_replace(lowered, '\s+', ' ', 'g');
    lowered := trim(lowered);
    IF lowered = '' THEN RETURN ''; END IF;
    tokens := regexp_split_to_array(lowered, ' ');
    i := 1;
    WHILE i <= coalesce(array_length(tokens, 1), 0) LOOP
        IF length(tokens[i]) = 1 THEN
            j := i;
            run := '';
            run_len := 0;
            WHILE j <= coalesce(array_length(tokens, 1), 0) AND length(tokens[j]) = 1 LOOP
                run := run || tokens[j];
                run_len := run_len + 1;
                j := j + 1;
            END LOOP;
            IF run_len >= 2 THEN
                out_tokens := array_append(out_tokens, run);
            ELSE
                out_tokens := array_append(out_tokens, tokens[i]);
            END IF;
            i := j;
        ELSE
            out_tokens := array_append(out_tokens, tokens[i]);
            i := i + 1;
        END IF;
    END LOOP;
    RETURN array_to_string(out_tokens, ' ');
END;
$$;

CREATE OR REPLACE FUNCTION public.comicvine_volume_run_key(volume_name text, start_year integer) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    base text;
    embedded integer := NULL;
    m text[];
BEGIN
    IF volume_name IS NULL THEN RETURN ''; END IF;
    base := regexp_replace(volume_name, '\s+', ' ', 'g');
    m := regexp_match(base, ' \(([0-9]{4})\)$');
    IF m IS NOT NULL THEN
        embedded := m[1]::integer;
        base := regexp_replace(base, ' \([0-9]{4}\)$', '');
    END IF;
    base := public.normalize_comicvine_title(base);
    IF base = '' THEN RETURN ''; END IF;
    IF start_year IS NOT NULL THEN
        RETURN base || '::y' || start_year;
    ELSIF embedded IS NOT NULL THEN
        RETURN base || '::y' || embedded;
    ELSE
        RETURN base;
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION public.comicvine_series_edition_key(publisher text, volume_name text, start_year integer) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    v text;
BEGIN
    v := public.comicvine_volume_run_key(volume_name, start_year);
    IF v = '' THEN RETURN NULL; END IF;
    RETURN 'series-edition:' || public.normalize_comicvine_title(COALESCE(publisher, '')) || ':' || v;
END;
$$;

CREATE OR REPLACE FUNCTION public.normalize_comicvine_number(value text) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    s text;
    groups text[];
    i int;
    valid boolean := true;
    a text;
    b text;
BEGIN
    IF value IS NULL THEN RETURN NULL; END IF;
    s := lower(trim(value));
    s := regexp_replace(s, '\s+', '', 'g');
    IF s = '' THEN RETURN NULL; END IF;
    IF position(',' in s) > 0 THEN
        groups := string_to_array(s, ',');
        IF array_length(groups, 1) IS NULL OR array_length(groups, 1) < 2 THEN
            RETURN NULL;
        END IF;
        IF length(groups[1]) < 1 OR length(groups[1]) > 3 THEN valid := false; END IF;
        FOR i IN 1..length(groups[1]) LOOP
            IF substr(groups[1], i, 1) !~ '[0-9]' THEN valid := false; END IF;
        END LOOP;
        FOR i IN 2..array_length(groups, 1) LOOP
            IF length(groups[i]) <> 3 THEN valid := false; END IF;
            FOR j IN 1..3 LOOP
                IF substr(groups[i], j, 1) !~ '[0-9]' THEN valid := false; END IF;
            END LOOP;
        END LOOP;
        IF NOT valid THEN RETURN NULL; END IF;
        s := array_to_string(groups, '');
    END IF;
    IF s ~ '^[0-9]+$' THEN
        s := ltrim(s, '0');
        IF s = '' THEN s := '0'; END IF;
        RETURN s;
    END IF;
    IF s ~ '^[0-9]+\.[0-9]+$' THEN
        a := split_part(s, '.', 1);
        b := split_part(s, '.', 2);
        a := ltrim(a, '0');
        IF a = '' THEN a := '0'; END IF;
        b := rtrim(b, '0');
        IF b = '' THEN RETURN a; END IF;
        RETURN a || '.' || b;
    END IF;
    RETURN NULL;
END;
$$;

CREATE OR REPLACE FUNCTION public.normalize_comicvine_issue_label(value text) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    simple text;
    n int;
    d int;
    a int;
    b int;
    r int;
    gcdv int;
    pos int;
    base_part text;
    suffix_part text;
    cleaned text;
    base_norm text;
    rest text;
BEGIN
    IF value IS NULL THEN RETURN ''; END IF;
    simple := lower(trim(value));
    simple := regexp_replace(simple, '^#+', '');
    simple := regexp_replace(simple, '\s+', ' ', 'g');
    simple := trim(simple);
    IF simple = '' THEN RETURN ''; END IF;

    -- unicode fractions
    simple := replace(simple, chr(189), '1/2');
    simple := replace(simple, chr(188), '1/4');
    simple := replace(simple, chr(190), '3/4');

    -- fraction
    IF simple ~ '^[0-9]+\s*/\s*[0-9]+$' THEN
        n := NULLIF(regexp_replace(split_part(simple, '/', 1), '\s', '', 'g'), '')::int;
        d := NULLIF(regexp_replace(split_part(simple, '/', 2), '\s', '', 'g'), '')::int;
        IF n IS NOT NULL AND d IS NOT NULL AND d <> 0 THEN
            a := n; b := d;
            WHILE b <> 0 LOOP r := a % b; a := b; b := r; END LOOP;
            gcdv := a;
            IF gcdv = 0 THEN gcdv := 1; END IF;
            RETURN (n / gcdv)::text || '/' || (d / gcdv)::text;
        END IF;
    END IF;

    -- point-one
    pos := strpos(simple, '.');
    IF pos > 0 THEN
        base_part := substr(simple, 1, pos - 1);
        suffix_part := substr(simple, pos + 1);
        IF base_part ~ '^[0-9,]+$' AND suffix_part <> '' THEN
            cleaned := regexp_replace(lower(suffix_part), '[^a-z0-9]', '', 'g');
            IF cleaned <> '' AND cleaned !~ '^[0-9]+$' THEN
                base_norm := public.normalize_comicvine_number(base_part);
                IF base_norm IS NOT NULL THEN
                    RETURN base_norm || '.' || upper(cleaned);
                END IF;
            END IF;
        END IF;
    END IF;

    -- numeric
    base_norm := public.normalize_comicvine_number(simple);
    IF base_norm IS NOT NULL THEN
        RETURN base_norm;
    END IF;

    -- annual prefix
    IF simple LIKE 'annual%' THEN
        rest := trim(substr(simple, 7));
        rest := regexp_replace(rest, '^[#\-:\s]+', '');
        rest := trim(rest);
        IF rest = '' THEN RETURN 'annual'; END IF;
        base_norm := public.normalize_comicvine_number(rest);
        IF base_norm IS NOT NULL THEN RETURN 'annual ' || base_norm; END IF;
        cleaned := regexp_replace(rest, '[^a-z0-9]', '', 'g');
        IF cleaned = '' THEN RETURN 'annual'; END IF;
        RETURN 'annual ' || upper(cleaned);
    END IF;

    -- special prefix
    IF simple LIKE 'special%' THEN
        rest := trim(substr(simple, 8));
        rest := regexp_replace(rest, '^[#\-:\s]+', '');
        rest := trim(rest);
        IF rest = '' THEN RETURN 'special'; END IF;
        base_norm := public.normalize_comicvine_number(rest);
        IF base_norm IS NOT NULL THEN RETURN 'special ' || base_norm; END IF;
        cleaned := regexp_replace(rest, '[^a-z0-9]', '', 'g');
        IF cleaned = '' THEN RETURN 'special'; END IF;
        RETURN 'special ' || upper(cleaned);
    END IF;

    RETURN simple;
END;
$$;

CREATE OR REPLACE FUNCTION public.comicvine_issue_edition_key(publisher text, volume_name text, start_year integer, issue_number text) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    v text;
    n text;
BEGIN
    v := public.comicvine_volume_run_key(volume_name, start_year);
    n := public.normalize_comicvine_issue_label(issue_number);
    IF v = '' OR n = '' THEN RETURN NULL; END IF;
    RETURN 'issue-edition:' || public.normalize_comicvine_title(COALESCE(publisher, '')) || ':' || v || ':' || n;
END;
$$;

-- Series backfill.
DO $$
BEGIN
    CREATE TEMP TABLE tmp_cv_series_evidence ON COMMIT DROP AS
    SELECT
        tsm.id AS personal_mapping_id,
        t.user_id,
        t.id AS thread_id,
        t.title AS volume_name,
        ei.id AS external_identity_id,
        ei.external_id,
        ei.metadata_json,
        tsm.status,
        tsm.confidence,
        tsm.evidence_source,
        '{}'::json AS evidence_json,
        public.comicvine_series_edition_key(
            ei.metadata_json ->> 'publisher',
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS edition_key,
        public.comicvine_volume_run_key(
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS volume_key,
        public.normalize_comicvine_title(COALESCE(ei.metadata_json ->> 'publisher', '')) AS publisher_key
    FROM public.thread_external_series_mappings tsm
    JOIN public.threads t ON t.id = tsm.thread_id
    JOIN public.external_identities ei ON ei.id = tsm.external_identity_id
    WHERE ei.provider = 'comicvine' AND ei.entity_type = 'series';

    DELETE FROM tmp_cv_series_evidence WHERE edition_key IS NULL;

    CREATE TEMP TABLE tmp_cv_series_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (external_identity_id)
        external_identity_id,
        edition_key,
        publisher_key,
        volume_key,
        status,
        confidence,
        evidence_source,
        evidence_json,
        user_id,
        personal_mapping_id
    FROM tmp_cv_series_evidence
    ORDER BY
        external_identity_id,
        CASE WHEN user_id = 1 AND status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        personal_mapping_id;

    -- Two identities can share one edition (two users' 'Batman' threads mapped
    -- to different ComicVine volumes); global_comicvine_series_mappings is also
    -- unique on edition_key, so resolve the per-identity winners down to one
    -- winner per edition under the same precedence. The loser's evidence is
    -- recorded as a conflict below.
    CREATE TEMP TABLE tmp_cv_series_final_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (edition_key)
        external_identity_id,
        edition_key,
        publisher_key,
        volume_key,
        status,
        confidence,
        evidence_source,
        evidence_json
    FROM tmp_cv_series_winners
    ORDER BY
        edition_key,
        CASE WHEN user_id = 1 AND status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        personal_mapping_id;

    INSERT INTO public.global_comicvine_series_mappings (
        identity_key, external_identity_id, edition_key, publisher_key, volume_key,
        status, provenance_source, confidence, evidence_json, created_at, updated_at
    )
    SELECT
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        w.external_identity_id,
        w.edition_key,
        w.publisher_key,
        w.volume_key,
        CASE WHEN w.status = 'confirmed' THEN 'confirmed' ELSE 'candidate' END,
        w.evidence_source,
        w.confidence,
        w.evidence_json::jsonb,
        now(), now()
    FROM tmp_cv_series_final_winners w
    JOIN public.external_identities ei ON ei.id = w.external_identity_id
    ON CONFLICT (external_identity_id) DO NOTHING;

    INSERT INTO public.global_comicvine_mapping_conflicts (
        mapping_kind, edition_key, winning_series_mapping_id, competing_identity_key,
        competing_external_identity_id, reason, evidence_json, resolved_at, created_at
    )
    SELECT DISTINCT ON (e.edition_key, e.external_identity_id)
        'series',
        e.edition_key,
        gm.id,
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        e.external_identity_id,
        CASE
            WHEN EXISTS (
                SELECT 1 FROM tmp_cv_series_evidence x
                WHERE x.edition_key = e.edition_key AND x.user_id = 1
                  AND x.status = 'confirmed' AND x.external_identity_id = e.external_identity_id
            ) AND EXISTS (
                SELECT 1 FROM tmp_cv_series_evidence y
                WHERE y.edition_key = e.edition_key AND y.user_id = 1
                  AND y.status = 'confirmed' AND y.external_identity_id <> e.external_identity_id
            ) THEN 'conflicting_user_1_confirmation'
            WHEN e.status = 'confirmed' THEN 'conflicting_confirmation'
            ELSE 'competing_evidence'
        END,
        jsonb_build_object(
            'user_id', e.user_id,
            'personal_mapping_id', e.personal_mapping_id,
            'status', e.status,
            'external_id', ei.external_id,
            'edition_key', e.edition_key
        ),
        NULL,
        now()
    FROM tmp_cv_series_evidence e
    JOIN public.global_comicvine_series_mappings gm ON gm.edition_key = e.edition_key
    JOIN public.external_identities ei ON ei.id = e.external_identity_id
    WHERE e.external_identity_id <> gm.external_identity_id
      AND e.status = 'confirmed'
    ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING;

    UPDATE public.threads t
    SET global_series_mapping_id = gm.id
    FROM tmp_cv_series_evidence e
    JOIN public.global_comicvine_series_mappings gm ON gm.edition_key = e.edition_key
    WHERE e.thread_id = t.id;
END $$;

-- Issue backfill.
DO $$
BEGIN
    CREATE TEMP TABLE tmp_cv_issue_evidence ON COMMIT DROP AS
    SELECT
        iem.id AS personal_mapping_id,
        t.user_id,
        i.id AS issue_id,
        i.thread_id,
        t.title AS volume_name,
        i.issue_number,
        ei.id AS external_identity_id,
        ei.external_id,
        ei.metadata_json,
        iem.status,
        iem.confidence,
        iem.evidence_source,
        iem.evidence_json,
        public.comicvine_issue_edition_key(
            ei.metadata_json ->> 'publisher',
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer,
            i.issue_number
        ) AS edition_key,
        public.comicvine_series_edition_key(
            ei.metadata_json ->> 'publisher',
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS series_edition_key,
        public.comicvine_volume_run_key(
            t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS volume_key,
        public.normalize_comicvine_title(COALESCE(ei.metadata_json ->> 'publisher', '')) AS publisher_key
    FROM public.issue_external_identity_mappings iem
    JOIN public.issues i ON i.id = iem.issue_id
    JOIN public.threads t ON t.id = i.thread_id
    JOIN public.external_identities ei ON ei.id = iem.external_identity_id
    WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue';

    DELETE FROM tmp_cv_issue_evidence WHERE edition_key IS NULL;

    CREATE TEMP TABLE tmp_cv_issue_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (external_identity_id)
        external_identity_id,
        edition_key,
        series_edition_key,
        publisher_key,
        volume_key,
        issue_number,
        status,
        confidence,
        evidence_source,
        evidence_json,
        user_id,
        personal_mapping_id
    FROM tmp_cv_issue_evidence
    ORDER BY
        external_identity_id,
        CASE WHEN user_id = 1 AND status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        personal_mapping_id;

    -- Two identities can share one issue edition (two users' threads with the
    -- same issue number mapped to different ComicVine issues); resolve the
    -- per-identity winners down to one winner per edition under the same
    -- precedence. The loser's evidence is recorded as a conflict below.
    CREATE TEMP TABLE tmp_cv_issue_final_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (edition_key)
        external_identity_id,
        edition_key,
        series_edition_key,
        publisher_key,
        volume_key,
        issue_number,
        status,
        confidence,
        evidence_source,
        evidence_json
    FROM tmp_cv_issue_winners
    ORDER BY
        edition_key,
        CASE WHEN user_id = 1 AND status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN status = 'confirmed' THEN 0 ELSE 1 END,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        personal_mapping_id;

    INSERT INTO public.global_comicvine_issue_mappings (
        identity_key, external_identity_id, edition_key, series_mapping_id,
        publisher_key, volume_key, issue_number_key,
        status, provenance_source, confidence, evidence_json, created_at, updated_at
    )
    SELECT
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        w.external_identity_id,
        w.edition_key,
        (SELECT gsm.id FROM public.global_comicvine_series_mappings gsm WHERE gsm.edition_key = w.series_edition_key),
        w.publisher_key,
        w.volume_key,
        public.normalize_comicvine_issue_label(w.issue_number),
        CASE WHEN w.status = 'confirmed' THEN 'confirmed' ELSE 'candidate' END,
        w.evidence_source,
        w.confidence,
        w.evidence_json::jsonb,
        now(), now()
    FROM tmp_cv_issue_final_winners w
    JOIN public.external_identities ei ON ei.id = w.external_identity_id
    ON CONFLICT (external_identity_id) DO NOTHING;

    INSERT INTO public.global_comicvine_mapping_conflicts (
        mapping_kind, edition_key, winning_issue_mapping_id, competing_identity_key,
        competing_external_identity_id, reason, evidence_json, resolved_at, created_at
    )
    SELECT DISTINCT ON (e.edition_key, e.external_identity_id)
        'issue',
        e.edition_key,
        gim.id,
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        e.external_identity_id,
        CASE
            WHEN EXISTS (
                SELECT 1 FROM tmp_cv_issue_evidence x
                WHERE x.edition_key = e.edition_key AND x.user_id = 1
                  AND x.status = 'confirmed' AND x.external_identity_id = e.external_identity_id
            ) AND EXISTS (
                SELECT 1 FROM tmp_cv_issue_evidence y
                WHERE y.edition_key = e.edition_key AND y.user_id = 1
                  AND y.status = 'confirmed' AND y.external_identity_id <> e.external_identity_id
            ) THEN 'conflicting_user_1_confirmation'
            WHEN e.status = 'confirmed' THEN 'conflicting_confirmation'
            ELSE 'competing_evidence'
        END,
        COALESCE(e.evidence_json::jsonb, '{}'::jsonb) || jsonb_build_object(
            'user_id', e.user_id,
            'personal_mapping_id', e.personal_mapping_id,
            'status', e.status,
            'external_id', ei.external_id,
            'edition_key', e.edition_key
        ),
        NULL,
        now()
    FROM tmp_cv_issue_evidence e
    JOIN public.global_comicvine_issue_mappings gim ON gim.edition_key = e.edition_key
    JOIN public.external_identities ei ON ei.id = e.external_identity_id
    WHERE e.external_identity_id <> gim.external_identity_id
      AND e.status = 'confirmed'
    ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING;

    UPDATE public.issues i
    SET global_issue_mapping_id = gim.id
    FROM tmp_cv_issue_evidence e
    JOIN public.global_comicvine_issue_mappings gim ON gim.edition_key = e.edition_key
    WHERE e.issue_id = i.id;
END $$;

-- Reconciliation view(s).
CREATE OR REPLACE VIEW public.global_comicvine_mapping_reconciliation_v AS
WITH series_evidence AS (
    SELECT
        tsm.thread_id AS target_id,
        t.user_id,
        ei.external_id,
        tsm.status,
        public.comicvine_series_edition_key(
            ei.metadata_json ->> 'publisher', t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer
        ) AS edition_key
    FROM public.thread_external_series_mappings tsm
    JOIN public.threads t ON t.id = tsm.thread_id
    JOIN public.external_identities ei ON ei.id = tsm.external_identity_id
    WHERE ei.provider = 'comicvine' AND ei.entity_type = 'series'
), series_agg AS (
    SELECT
        edition_key,
        count(*)::integer AS personal_mapping_count,
        count(DISTINCT user_id)::integer AS distinct_user_count,
        count(*) FILTER (WHERE status = 'confirmed')::integer AS confirmed_count,
        array_agg(DISTINCT external_id) FILTER (WHERE user_id = 1 AND status = 'confirmed') AS user_1_confirmed_external_ids
    FROM series_evidence
    WHERE edition_key IS NOT NULL
    GROUP BY edition_key
), issue_evidence AS (
    SELECT
        i.id AS target_id,
        t.user_id,
        ei.external_id,
        iem.status,
        public.comicvine_issue_edition_key(
            ei.metadata_json ->> 'publisher', t.title,
            NULLIF(ei.metadata_json ->> 'start_year', '')::integer,
            i.issue_number
        ) AS edition_key
    FROM public.issue_external_identity_mappings iem
    JOIN public.issues i ON i.id = iem.issue_id
    JOIN public.threads t ON t.id = i.thread_id
    JOIN public.external_identities ei ON ei.id = iem.external_identity_id
    WHERE ei.provider = 'comicvine' AND ei.entity_type = 'issue'
), issue_agg AS (
    SELECT
        edition_key,
        count(*)::integer AS personal_mapping_count,
        count(DISTINCT user_id)::integer AS distinct_user_count,
        count(*) FILTER (WHERE status = 'confirmed')::integer AS confirmed_count,
        array_agg(DISTINCT external_id) FILTER (WHERE user_id = 1 AND status = 'confirmed') AS user_1_confirmed_external_ids
    FROM issue_evidence
    WHERE edition_key IS NOT NULL
    GROUP BY edition_key
)
SELECT
    'series'::text AS mapping_kind,
    gm.edition_key,
    gm.id AS global_mapping_id,
    ei.external_id AS winning_external_id,
    COALESCE(sa.user_1_confirmed_external_ids, '{}'::text[]) AS user_1_confirmed_external_ids,
    (ei.external_id = ANY(COALESCE(sa.user_1_confirmed_external_ids, '{}'::text[]))) AS retained_user_1_confirmed,
    COALESCE(sa.personal_mapping_count, 0) AS personal_mapping_count,
    COALESCE(sa.distinct_user_count, 0) AS distinct_user_count,
    COALESCE(sa.confirmed_count, 0) AS confirmed_count,
    (SELECT count(*)::integer FROM public.global_comicvine_mapping_conflicts c
       WHERE c.mapping_kind = 'series' AND c.edition_key = gm.edition_key) AS conflict_count
FROM public.global_comicvine_series_mappings gm
JOIN public.external_identities ei ON ei.id = gm.external_identity_id
LEFT JOIN series_agg sa ON sa.edition_key = gm.edition_key
UNION ALL
SELECT
    'issue'::text AS mapping_kind,
    gim.edition_key,
    gim.id AS global_mapping_id,
    ei.external_id AS winning_external_id,
    COALESCE(ia.user_1_confirmed_external_ids, '{}'::text[]) AS user_1_confirmed_external_ids,
    (ei.external_id = ANY(COALESCE(ia.user_1_confirmed_external_ids, '{}'::text[]))) AS retained_user_1_confirmed,
    COALESCE(ia.personal_mapping_count, 0) AS personal_mapping_count,
    COALESCE(ia.distinct_user_count, 0) AS distinct_user_count,
    COALESCE(ia.confirmed_count, 0) AS confirmed_count,
    (SELECT count(*)::integer FROM public.global_comicvine_mapping_conflicts c
       WHERE c.mapping_kind = 'issue' AND c.edition_key = gim.edition_key) AS conflict_count
FROM public.global_comicvine_issue_mappings gim
JOIN public.external_identities ei ON ei.id = gim.external_identity_id
LEFT JOIN issue_agg ia ON ia.edition_key = gim.edition_key;

CREATE OR REPLACE VIEW public.global_comicvine_mappings_reconciliation_v AS
    SELECT * FROM public.global_comicvine_mapping_reconciliation_v;
CREATE OR REPLACE VIEW public.global_comicvine_mapping_reconciliation_report_v AS
    SELECT * FROM public.global_comicvine_mapping_reconciliation_v;
CREATE OR REPLACE VIEW public.global_comicvine_reconciliation_v AS
    SELECT * FROM public.global_comicvine_mapping_reconciliation_v;
