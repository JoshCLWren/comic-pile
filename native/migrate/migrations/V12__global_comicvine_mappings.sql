-- #6201: make ComicVine issue and series mappings global.
--
-- `external_identities` is already global (provider / entity type / external
-- id). What is still user-scoped today is the *decision* of which ComicVine
-- identity a comic refers to: `issue_external_identity_mappings` points at a
-- user-owned issue and `thread_external_series_mappings` at a user-owned
-- thread, so both inherit `threads.user_id`.
--
-- This migration adds the shared canonical mapping authority plus an explicit
-- alias layer. Existing evidence is copied, never rewritten: personal rows,
-- memberships, reading state, ratings, history, corrections and ordering stay
-- untouched. When users disagree about the same canonical comic, a confirmed
-- user-1 mapping wins (owner preservation); ambiguous or conflicting user-1
-- evidence is *not* merged and is retained in the conflict ledger for explicit
-- resolution instead. The whole migration is repeatable.

CREATE TABLE public.comicvine_global_mappings (
    id bigserial NOT NULL,
    scope character varying(10) NOT NULL,
    canonical_key character varying(200) NOT NULL,
    external_identity_id integer NOT NULL,
    status character varying(20) NOT NULL DEFAULT 'confirmed',
    authority character varying(40) NOT NULL DEFAULT 'user_confirmed',
    provenance_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT comicvine_global_mappings_pkey PRIMARY KEY (id),
    CONSTRAINT uq_comicvine_global_mapping UNIQUE (scope, canonical_key),
    CONSTRAINT ck_comicvine_global_mapping_scope CHECK (((scope)::text = ANY ((ARRAY['issue'::character varying, 'series'::character varying])::text[]))),
    CONSTRAINT ck_comicvine_global_mapping_status CHECK (((status)::text = ANY ((ARRAY['confirmed'::character varying, 'candidate'::character varying, 'rejected'::character varying])::text[]))),
    CONSTRAINT fk_comicvine_global_mapping_identity FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT
);

-- Explicit aliases connect an edition-aware local comic reference to the
-- canonical identity. The alias key includes volume year and publisher when
-- provider metadata carries them; for issues it also includes the issue
-- number (annuals/specials/suffixes/variants included). A title or issue
-- number alone never merges two editions. Ambiguous references are not
-- inserted; they stay in the conflict ledger until explicitly resolved.
CREATE TABLE public.comicvine_canonical_aliases (
    id bigserial NOT NULL,
    scope character varying(10) NOT NULL,
    alias_key character varying(300) NOT NULL,
    canonical_key character varying(200) NOT NULL,
    status character varying(20) NOT NULL DEFAULT 'confirmed',
    provenance_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT comicvine_canonical_aliases_pkey PRIMARY KEY (id),
    CONSTRAINT uq_comicvine_canonical_alias UNIQUE (scope, alias_key),
    CONSTRAINT ck_comicvine_canonical_alias_scope CHECK (((scope)::text = ANY ((ARRAY['issue'::character varying, 'series'::character varying])::text[]))),
    CONSTRAINT fk_comicvine_canonical_alias_mapping FOREIGN KEY (scope, canonical_key) REFERENCES public.comicvine_global_mappings(scope, canonical_key) ON DELETE RESTRICT
);

-- A trusted (owner-1) correction changes the shared mapping's canonical value
-- here, instead of rewriting raw provider metadata_json (whose exact JSON text
-- is part of the frozen Python-parity provider_value contract).
CREATE TABLE public.comicvine_global_corrections (
    id bigserial NOT NULL,
    external_identity_id integer NOT NULL,
    field_name character varying(100) NOT NULL,
    canonical_value text NOT NULL,
    updated_by integer NOT NULL,
    reverted_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT comicvine_global_corrections_pkey PRIMARY KEY (id),
    CONSTRAINT uq_comicvine_global_correction UNIQUE (external_identity_id, field_name),
    CONSTRAINT fk_comicvine_global_correction_identity FOREIGN KEY (external_identity_id)
        REFERENCES public.external_identities(id) ON DELETE CASCADE
);

-- Conflicts are evidence, never silent resolution. An unresolved row keeps
-- every existing local mapping in place until an authorized decision records a
-- resolution; a resolved row documents which user-1 identity was chosen and
-- which competing identities were retained.
CREATE TABLE public.comicvine_mapping_conflicts (
    id bigserial NOT NULL,
    scope character varying(10) NOT NULL,
    alias_key character varying(300) NOT NULL,
    reason character varying(60) NOT NULL,
    resolution character varying(30) NOT NULL DEFAULT 'unresolved',
    resolved_canonical_key character varying(200),
    evidence_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT comicvine_mapping_conflicts_pkey PRIMARY KEY (id),
    CONSTRAINT uq_comicvine_mapping_conflict UNIQUE (scope, alias_key, reason),
    CONSTRAINT ck_comicvine_mapping_conflict_scope CHECK (((scope)::text = ANY ((ARRAY['issue'::character varying, 'series'::character varying])::text[]))),
    CONSTRAINT ck_comicvine_mapping_conflict_resolution CHECK (((resolution)::text = ANY ((ARRAY['unresolved'::character varying, 'user_1_authoritative'::character varying, 'other_user_confirmed'::character varying])::text[])))
);

-- The backfill is a stored, repeatable function: the migration calls it once
-- and pre/post reconciliation (or a later authorized repair) can call it again
-- after new evidence is seeded. It is idempotent by construction.
CREATE OR REPLACE FUNCTION public.refresh_comicvine_global_mappings()
RETURNS void
LANGUAGE plpgsql
AS $function$
BEGIN
-- ---------------------------------------------------------------------------
-- Canonical identities: one row per provider-native comic identity that any
-- confirmed local mapping already uses. ComicVine volume and issue ids are
-- edition-aware by construction, so distinct editions stay distinct.
-- ---------------------------------------------------------------------------

INSERT INTO public.comicvine_global_mappings
    (scope, canonical_key, external_identity_id, authority, provenance_json)
SELECT 'series', 'comicvine:series:' || e.external_id, e.id,
       CASE WHEN bool_or(t.user_id = 1) THEN 'owner_user_1' ELSE 'user_confirmed' END,
       jsonb_build_object(
           'entity_type', 'series',
           'confirmed_users', (SELECT jsonb_agg(DISTINCT t2.user_id ORDER BY t2.user_id)
                               FROM public.thread_external_series_mappings m2
                               JOIN public.threads t2 ON t2.id = m2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.thread_external_series_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE SET authority = CASE
    WHEN EXCLUDED.authority = 'owner_user_1' THEN 'owner_user_1'
    WHEN public.comicvine_global_mappings.authority = 'trusted_correction' THEN 'trusted_correction'
    ELSE EXCLUDED.authority END,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

INSERT INTO public.comicvine_global_mappings
    (scope, canonical_key, external_identity_id, authority, provenance_json)
SELECT 'issue', 'comicvine:issue:' || e.external_id, e.id,
       CASE WHEN bool_or(t.user_id = 1) THEN 'owner_user_1' ELSE 'user_confirmed' END,
       jsonb_build_object(
           'entity_type', 'issue',
           'confirmed_users', (SELECT jsonb_agg(DISTINCT t2.user_id ORDER BY t2.user_id)
                               FROM public.issue_external_identity_mappings m2
                               JOIN public.issues i2 ON i2.id = m2.issue_id
                               JOIN public.threads t2 ON t2.id = i2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.issue_external_identity_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE SET authority = CASE
    WHEN EXCLUDED.authority = 'owner_user_1' THEN 'owner_user_1'
    WHEN public.comicvine_global_mappings.authority = 'trusted_correction' THEN 'trusted_correction'
    ELSE EXCLUDED.authority END,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

-- ---------------------------------------------------------------------------
-- Evidence and deterministic conflict resolution. Only confirmed mappings
-- compete. User 1's single confirmed identity wins regardless of insertion
-- order; nonconfirmed user-1 evidence never displaces a confirmed mapping;
-- conflicting user-1 evidence (or competing other-user confirmations with no
-- user-1 decision) is retained as an unresolved conflict and mints no alias.
-- ---------------------------------------------------------------------------

CREATE TEMP TABLE comicvine_mapping_evidence ON COMMIT DROP AS
SELECT 'series'::character varying(10) AS scope,
       lower(btrim(COALESCE(NULLIF(e.metadata_json ->> 'name', ''), t.title))) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                          e.metadata_json ->> 'start_year',
                          e.metadata_json -> 'volume' ->> 'start_year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json -> 'publisher' ->> 'name',
                                   e.metadata_json ->> 'publisher', '')) AS alias_key,
       e.external_id, t.user_id, m.status,
       (lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                       e.metadata_json ->> 'start_year',
                       e.metadata_json -> 'volume' ->> 'start_year', '')) <> ''
        AND lower(COALESCE(e.metadata_json -> 'publisher' ->> 'name',
                           e.metadata_json ->> 'publisher', '')) <> '') AS has_edition
FROM public.thread_external_series_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
UNION ALL
SELECT 'issue'::character varying(10),
       lower(btrim(t.title)) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                          e.metadata_json ->> 'start_year',
                          e.metadata_json -> 'volume' ->> 'start_year',
                          sm.metadata_json ->> 'volume_year', sm.metadata_json ->> 'year',
                          sm.metadata_json ->> 'start_year',
                          sm.metadata_json -> 'volume' ->> 'start_year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json -> 'publisher' ->> 'name',
                                   e.metadata_json ->> 'publisher',
                                   sm.metadata_json -> 'publisher' ->> 'name',
                                   sm.metadata_json ->> 'publisher', '')) ||
           '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))),
       e.external_id, t.user_id, m.status,
       (lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                       e.metadata_json ->> 'start_year',
                       e.metadata_json -> 'volume' ->> 'start_year',
                       sm.metadata_json ->> 'volume_year', sm.metadata_json ->> 'year',
                       sm.metadata_json ->> 'start_year',
                       sm.metadata_json -> 'volume' ->> 'start_year', '')) <> ''
        AND lower(COALESCE(e.metadata_json -> 'publisher' ->> 'name',
                           e.metadata_json ->> 'publisher',
                           sm.metadata_json -> 'publisher' ->> 'name',
                           sm.metadata_json ->> 'publisher', '')) <> '')
FROM public.issue_external_identity_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
LEFT JOIN LATERAL (
    SELECT se.metadata_json
    FROM public.thread_external_series_mappings sm2
    JOIN public.external_identities se ON se.id = sm2.external_identity_id
    WHERE sm2.thread_id = i.thread_id AND sm2.status = 'confirmed'
    ORDER BY sm2.id LIMIT 1
) sm ON true
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue';

CREATE TEMP TABLE comicvine_mapping_decisions ON COMMIT DROP AS
SELECT scope, alias_key,
       count(DISTINCT CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_confirmed_ids,
       count(DISTINCT CASE WHEN status = 'confirmed' THEN external_id END) AS confirmed_ids,
       min(CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_choice,
       min(CASE WHEN status = 'confirmed' THEN external_id END) AS any_choice,
       bool_or(has_edition) AS has_edition,
       jsonb_agg(jsonb_build_object('user_id', user_id, 'external_id', external_id, 'status', status)
                 ORDER BY user_id, external_id, status) AS evidence
FROM comicvine_mapping_evidence
GROUP BY scope, alias_key;

-- A repeatable backfill must converge with a fresh migration: replace the
-- aliases and conflicts *this function* derived on the previous run, keeping
-- runtime-written evidence (which has neither decision marker). Without this
-- a later user-1 confirmation would leave stale canonical keys and resolutions
-- in place, so pre/post reconciliation could not compare exact decisions.
DELETE FROM public.comicvine_canonical_aliases
WHERE provenance_json ? 'resolved_by';
DELETE FROM public.comicvine_mapping_conflicts
WHERE evidence_json ? 'user1_confirmed_ids';

INSERT INTO public.comicvine_mapping_conflicts
    (scope, alias_key, reason, resolution, resolved_canonical_key, evidence_json)
SELECT scope, alias_key,
       CASE WHEN user1_confirmed_ids > 1 THEN 'user1_conflicting_confirmed'
            ELSE 'conflicting_confirmations' END,
       -- A conflict with no chosen canonical key is still unresolved: never
       -- label it 'other_user_confirmed' when chosen IS NULL, or the coverage
       -- view hides a genuine multi-conflict from reconciliation.
       CASE WHEN user1_confirmed_ids > 1 THEN 'unresolved'
            WHEN user1_confirmed_ids = 1 AND chosen IS NOT NULL THEN 'user_1_authoritative'
            WHEN chosen IS NOT NULL THEN 'other_user_confirmed'
            ELSE 'unresolved' END,
       CASE WHEN chosen IS NOT NULL
            THEN (CASE WHEN scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || chosen
            ELSE NULL END,
       jsonb_build_object('evidence', evidence, 'user1_confirmed_ids', user1_confirmed_ids,
                          'confirmed_ids', confirmed_ids, 'chosen_external_id', chosen)
FROM (
    SELECT d.*,
           CASE WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
                WHEN d.user1_confirmed_ids > 1 THEN NULL
                WHEN d.confirmed_ids = 1 THEN d.any_choice
                ELSE NULL END AS chosen
    FROM comicvine_mapping_decisions d
) resolved
WHERE confirmed_ids > 1
ON CONFLICT (scope, alias_key, reason) DO UPDATE
SET resolution = EXCLUDED.resolution,
    resolved_canonical_key = EXCLUDED.resolved_canonical_key,
    evidence_json = EXCLUDED.evidence_json,
    updated_at = now();

INSERT INTO public.comicvine_canonical_aliases
    (scope, alias_key, canonical_key, provenance_json)
SELECT scope, alias_key,
       (CASE WHEN scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || chosen,
       jsonb_build_object('evidence', evidence, 'resolved_by',
                          CASE WHEN user1_confirmed_ids = 1 THEN 'user_1_authoritative' ELSE 'other_user_confirmed' END)
FROM (
    SELECT d.*,
           CASE WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
                WHEN d.user1_confirmed_ids > 1 THEN NULL
                WHEN d.confirmed_ids = 1 THEN d.any_choice
                ELSE NULL END AS chosen
    FROM comicvine_mapping_decisions d
) resolved
WHERE chosen IS NOT NULL
  AND resolved.has_edition
  AND EXISTS (SELECT 1 FROM public.comicvine_global_mappings g
              WHERE g.scope = resolved.scope AND g.canonical_key =
                    (CASE WHEN resolved.scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || resolved.chosen)
ON CONFLICT (scope, alias_key) DO UPDATE SET
    canonical_key = EXCLUDED.canonical_key,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

DROP TABLE comicvine_mapping_decisions;
DROP TABLE comicvine_mapping_evidence;
END;
$function$;

SELECT public.refresh_comicvine_global_mappings();

-- Reconciliation surface for migration pre/post comparison. Counts are
-- deliberately decomposed so a reviewer can compare exact canonical keys and
-- unresolved conflicts, not only aggregates.
CREATE OR REPLACE VIEW public.comicvine_global_mapping_coverage AS
SELECT scope,
       count(*) AS canonical_mappings,
       count(*) FILTER (WHERE authority = 'owner_user_1') AS user1_authoritative,
       (SELECT count(*) FROM public.comicvine_canonical_aliases a WHERE a.scope = m.scope) AS aliases,
       (SELECT count(*) FROM public.comicvine_mapping_conflicts c
         WHERE c.scope = m.scope AND c.resolution = 'unresolved') AS unresolved_conflicts,
       jsonb_agg(DISTINCT canonical_key ORDER BY canonical_key) AS canonical_keys
FROM public.comicvine_global_mappings m
GROUP BY scope;

COMMENT ON TABLE public.comicvine_global_mappings IS
    '#6201 global ComicVine canonical mapping authority (no user ownership)';
COMMENT ON TABLE public.comicvine_canonical_aliases IS
    '#6201 edition-aware local references resolved to canonical ComicVine identities';
COMMENT ON TABLE public.comicvine_mapping_conflicts IS
    '#6201 retained evidence for ambiguous or conflicting mapping decisions';
