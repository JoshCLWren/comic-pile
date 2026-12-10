-- #6570 (deploy-fix for #6517): repair the global ComicVine mapping backfill
-- so one external identity that backs several editions no longer violates
-- uq_global_comicvine_*_external_identity.
--
-- V15 selected winners per edition (DISTINCT ON (edition_key)) but inserted
-- them into global tables whose external_identity_id column is UNIQUE. When
-- one ComicVine identity backs two editions -- for example two users' threads
-- titled 'Batman' and 'Batman (2011)' mapped to the same external identity --
-- each edition won a row for the same identity, and the second insert violated
-- UNIQUE (external_identity_id); ON CONFLICT (edition_key) does not cover that
-- column. V15 never applies anywhere: its transaction rolls back on failure,
-- and every environment that has V15 pending still fails on the same
-- production rows, so the corrected backfill can live here as a new append-only
-- migration (V15 itself is corrected in place for fresh runs).
--
-- The repair selects winners per external identity -- the identity is the unit
-- a global mapping can represent -- under V15's precedence (user 1 confirmed,
-- then confirmed, then user 1, then user id, then personal mapping id). Every
-- confirmed claim of a losing edition of a winning identity is recorded as a
-- conflict for that identity's winner mapping, preserving V15's evidence rules
-- (reason precedence, DISTINCT ON, ON CONFLICT DO NOTHING). The reconciliation
-- views are recreated with the same text V15 emitted, so no schema drift is
-- left behind. Idempotent: every statement uses ON CONFLICT / upsert semantics.

-- Series repair.
DO $$
BEGIN
    CREATE TEMP TABLE tmp_cv_repair_series_evidence ON COMMIT DROP AS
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

    DELETE FROM tmp_cv_repair_series_evidence WHERE edition_key IS NULL;

    CREATE TEMP TABLE tmp_cv_repair_series_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (external_identity_id)
        external_identity_id,
        publisher_key,
        volume_key,
        edition_key,
        status,
        confidence,
        evidence_source,
        evidence_json,
        user_id,
        personal_mapping_id
    FROM tmp_cv_repair_series_evidence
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
    -- winner per edition under the same precedence.
    CREATE TEMP TABLE tmp_cv_repair_series_final_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (edition_key)
        external_identity_id,
        publisher_key,
        volume_key,
        edition_key,
        status,
        confidence,
        evidence_source,
        evidence_json
    FROM tmp_cv_repair_series_winners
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
    FROM tmp_cv_repair_series_final_winners w
    JOIN public.external_identities ei ON ei.id = w.external_identity_id
    ON CONFLICT (external_identity_id) DO UPDATE
        SET edition_key = EXCLUDED.edition_key,
            publisher_key = EXCLUDED.publisher_key,
            volume_key = EXCLUDED.volume_key,
            status = EXCLUDED.status,
            provenance_source = EXCLUDED.provenance_source,
            confidence = EXCLUDED.confidence,
            updated_at = now();

    INSERT INTO public.global_comicvine_mapping_conflicts (
        mapping_kind, edition_key, winning_series_mapping_id, competing_identity_key,
        competing_external_identity_id, reason, evidence_json, resolved_at, created_at
    )
    SELECT DISTINCT ON (e.edition_key, e.external_identity_id)
        'series',
        w.edition_key,
        gm.id,
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        e.external_identity_id,
        CASE
            WHEN EXISTS (
                SELECT 1 FROM tmp_cv_repair_series_evidence x
                WHERE x.external_identity_id = e.external_identity_id AND x.user_id = 1
                  AND x.status = 'confirmed' AND x.edition_key = w.edition_key
            ) AND EXISTS (
                SELECT 1 FROM tmp_cv_repair_series_evidence y
                WHERE y.external_identity_id = e.external_identity_id AND y.user_id = 1
                  AND y.status = 'confirmed' AND y.edition_key <> w.edition_key
            ) THEN 'conflicting_user_1_confirmation'
            ELSE 'conflicting_confirmation'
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
    FROM tmp_cv_repair_series_evidence e
    JOIN tmp_cv_repair_series_winners w ON w.external_identity_id = e.external_identity_id
    JOIN public.global_comicvine_series_mappings gm ON gm.external_identity_id = w.external_identity_id
    JOIN public.external_identities ei ON ei.id = e.external_identity_id
    WHERE e.edition_key <> w.edition_key
      AND e.status = 'confirmed'
    ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING;

    UPDATE public.threads t
    SET global_series_mapping_id = gm.id
    FROM tmp_cv_repair_series_evidence e
    JOIN public.global_comicvine_series_mappings gm ON gm.external_identity_id = e.external_identity_id
    WHERE e.thread_id = t.id;
END $$;

-- Issue repair.
DO $$
BEGIN
    CREATE TEMP TABLE tmp_cv_repair_issue_evidence ON COMMIT DROP AS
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

    DELETE FROM tmp_cv_repair_issue_evidence WHERE edition_key IS NULL;

    CREATE TEMP TABLE tmp_cv_repair_issue_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (external_identity_id)
        external_identity_id,
        series_edition_key,
        publisher_key,
        volume_key,
        issue_number,
        edition_key,
        status,
        confidence,
        evidence_source,
        evidence_json,
        user_id,
        personal_mapping_id
    FROM tmp_cv_repair_issue_evidence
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
    -- precedence.
    CREATE TEMP TABLE tmp_cv_repair_issue_final_winners ON COMMIT DROP AS
    SELECT DISTINCT ON (edition_key)
        external_identity_id,
        series_edition_key,
        publisher_key,
        volume_key,
        issue_number,
        edition_key,
        status,
        confidence,
        evidence_source,
        evidence_json
    FROM tmp_cv_repair_issue_winners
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
    FROM tmp_cv_repair_issue_final_winners w
    JOIN public.external_identities ei ON ei.id = w.external_identity_id
    ON CONFLICT (external_identity_id) DO UPDATE
        SET edition_key = EXCLUDED.edition_key,
            series_mapping_id = EXCLUDED.series_mapping_id,
            publisher_key = EXCLUDED.publisher_key,
            volume_key = EXCLUDED.volume_key,
            issue_number_key = EXCLUDED.issue_number_key,
            status = EXCLUDED.status,
            provenance_source = EXCLUDED.provenance_source,
            confidence = EXCLUDED.confidence,
            updated_at = now();

    INSERT INTO public.global_comicvine_mapping_conflicts (
        mapping_kind, edition_key, winning_issue_mapping_id, competing_identity_key,
        competing_external_identity_id, reason, evidence_json, resolved_at, created_at
    )
    SELECT DISTINCT ON (e.edition_key, e.external_identity_id)
        'issue',
        w.edition_key,
        gim.id,
        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
        e.external_identity_id,
        CASE
            WHEN EXISTS (
                SELECT 1 FROM tmp_cv_repair_issue_evidence x
                WHERE x.external_identity_id = e.external_identity_id AND x.user_id = 1
                  AND x.status = 'confirmed' AND x.edition_key = w.edition_key
            ) AND EXISTS (
                SELECT 1 FROM tmp_cv_repair_issue_evidence y
                WHERE y.external_identity_id = e.external_identity_id AND y.user_id = 1
                  AND y.status = 'confirmed' AND y.edition_key <> w.edition_key
            ) THEN 'conflicting_user_1_confirmation'
            ELSE 'conflicting_confirmation'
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
    FROM tmp_cv_repair_issue_evidence e
    JOIN tmp_cv_repair_issue_winners w ON w.external_identity_id = e.external_identity_id
    JOIN public.global_comicvine_issue_mappings gim ON gim.external_identity_id = w.external_identity_id
    JOIN public.external_identities ei ON ei.id = e.external_identity_id
    WHERE e.edition_key <> w.edition_key
      AND e.status = 'confirmed'
    ON CONFLICT (mapping_kind, edition_key, competing_identity_key) DO NOTHING;

    UPDATE public.issues i
    SET global_issue_mapping_id = gim.id
    FROM tmp_cv_repair_issue_evidence e
    JOIN public.global_comicvine_issue_mappings gim ON gim.external_identity_id = e.external_identity_id
    WHERE e.issue_id = i.id;
END $$;

-- Reconciliation view(s): same text V15 emitted, recreated here so a database
-- repaired through this path still gets the view (and so a partial V15 state
-- cannot leave drift behind).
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
