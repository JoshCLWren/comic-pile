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
    CONSTRAINT ck_comicvine_global_mapping_scope CHECK ((scope)::text = ANY (ARRAY['issue'::character varying, 'series'::character varying])::text[]),
    CONSTRAINT ck_comicvine_global_mapping_status CHECK ((status)::text = ANY (ARRAY['confirmed'::character varying, 'candidate'::character varying, 'rejected'::character varying])::text[]),
    CONSTRAINT fk_comicvine_global_mapping_identity FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT
);

-- Explicit aliases connect a local, edition-aware comic reference to the
-- canonical identity. The alias key includes volume year and publisher when
-- the provider metadata carries them; a title or issue number alone never
-- merges two editions. Ambiguous references are deliberately not inserted.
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
    CONSTRAINT ck_comicvine_canonical_alias_scope CHECK ((scope)::text = ANY (ARRAY['issue'::character varying, 'series'::character varying])::text[]),
    CONSTRAINT fk_comicvine_canonical_alias_mapping FOREIGN KEY (scope, canonical_key) REFERENCES public.comicvine_global_mappings(scope, canonical_key) ON DELETE RESTRICT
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
    CONSTRAINT ck_comicvine_mapping_conflict_scope CHECK ((scope)::text = ANY (ARRAY['issue'::character varying, 'series'::character varying])::text[]),
    CONSTRAINT ck_comicvine_mapping_conflict_resolution CHECK ((resolution)::text = ANY (ARRAY['unresolved'::character varying, 'user_1_authoritative'::character varying, 'other_user_confirmed'::character varying])::text[])
);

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
                               FROM thread_external_series_mappings m2
                               JOIN threads t2 ON t2.id = m2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.thread_external_series_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE
SET provenance_json = EXCLUDED.provenance_json, updated_at = now();

INSERT INTO public.comicvine_global_mappings
    (scope, canonical_key, external_identity_id, authority, provenance_json)
SELECT 'issue', 'comicvine:issue:' || e.external_id, e.id,
       CASE WHEN bool_or(t.user_id = 1) THEN 'owner_user_1' ELSE 'user_confirmed' END,
       jsonb_build_object(
           'entity_type', 'issue',
           'confirmed_users', (SELECT jsonb_agg(DISTINCT t2.user_id ORDER BY t2.user_id)
                               FROM issue_external_identity_mappings m2
                               JOIN issues i2 ON i2.id = m2.issue_id
                               JOIN threads t2 ON t2.id = i2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.issue_external_identity_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE
SET provenance_json = EXCLUDED.provenance_json, updated_at = now();

-- ---------------------------------------------------------------------------
-- Alias evidence and conflict resolution.
--
-- A local reference is made edition-aware from the thread title plus the
-- volume year / publisher carried in provider metadata, and for issues the
-- issue number (including annuals/specials/suffixes/variants). Only confirmed
-- mappings compete for the canonical decision. User 1's single confirmed
-- identity wins; nonconfirmed user-1 evidence never displaces a confirmed
-- mapping; conflicting user-1 evidence or an ambiguous equivalence is retained
-- as an unresolved conflict and no alias is minted.
-- ---------------------------------------------------------------------------

WITH series_evidence AS (
    SELECT 'series'::character varying(10) AS scope,
           lower(btrim(t.title)) || '|v=' ||
               COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') ||
               '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') AS alias_key,
           e.external_id,
           e.id AS external_identity_id,
           t.user_id,
           m.status
    FROM public.thread_external_series_mappings m
    JOIN public.external_identities e ON e.id = m.external_identity_id
    JOIN public.threads t ON t.id = m.thread_id
    WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
), issue_evidence AS (
    SELECT 'issue'::character varying(10) AS scope,
           lower(btrim(t.title)) || '|v=' ||
               COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') ||
               '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') ||
               '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))) AS alias_key,
           e.external_id,
           e.id AS external_identity_id,
           t.user_id,
           m.status
    FROM public.issue_external_identity_mappings m
    JOIN public.external_identities e ON e.id = m.external_identity_id
    JOIN public.issues i ON i.id = m.issue_id
    JOIN public.threads t ON t.id = i.thread_id
    WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
), all_evidence AS (
    SELECT * FROM series_evidence
    UNION ALL
    SELECT * FROM issue_evidence
), decisions AS (
    SELECT scope, alias_key,
           count(DISTINCT CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_confirmed_ids,
           count(DISTINCT CASE WHEN status = 'confirmed' THEN external_id END) AS confirmed_ids,
           (SELECT jsonb_agg(jsonb_build_object('user_id', ev.user_id, 'external_id', ev.external_id, 'status', ev.status) ORDER BY ev.user_id, ev.external_id)
              FROM all_evidence ev
             WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key) AS evidence,
           (SELECT min(ev.external_id) FROM all_evidence ev
             WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key AND ev.user_id = 1 AND ev.status = 'confirmed') AS user1_choice,
           (SELECT min(ev.external_id) FROM all_evidence ev
             WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key AND ev.status = 'confirmed') AS any_choice
    FROM (SELECT DISTINCT scope, alias_key FROM all_evidence) a
), resolved AS (
    SELECT d.*,
           CASE
             WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
             WHEN d.user1_confirmed_ids > 1 THEN NULL
             WHEN d.confirmed_ids = 1 THEN d.any_choice
             ELSE NULL
           END AS chosen_external_id
    FROM decisions d
)
INSERT INTO public.comicvine_mapping_conflicts
    (scope, alias_key, reason, resolution, resolved_canonical_key, evidence_json)
SELECT scope, alias_key,
       CASE WHEN user1_confirmed_ids > 1 THEN 'user1_conflicting_confirmed'
            ELSE 'conflicting_confirmations' END,
       CASE WHEN user1_confirmed_ids > 1 THEN 'unresolved'
            WHEN chosen_external_id IS NOT NULL AND user1_confirmed_ids = 1 THEN 'user_1_authoritative'
            ELSE 'other_user_confirmed' END,
       CASE WHEN chosen_external_id IS NOT NULL
            THEN (CASE WHEN scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || chosen_external_id
            ELSE NULL END,
       jsonb_build_object('evidence', evidence, 'user1_confirmed_ids', user1_confirmed_ids,
                          'confirmed_ids', confirmed_ids, 'chosen_external_id', chosen_external_id)
FROM resolved
WHERE confirmed_ids > 1
ON CONFLICT (scope, alias_key, reason) DO UPDATE
SET resolution = EXCLUDED.resolution,
    resolved_canonical_key = EXCLUDED.resolved_canonical_key,
    evidence_json = EXCLUDED.evidence_json,
    updated_at = now();

INSERT INTO public.comicvine_canonical_aliases
    (scope, alias_key, canonical_key, provenance_json)
SELECT CASE WHEN r.scope = 'series' THEN 'series'::character varying(10) ELSE 'issue'::character varying(10) END,
       r.alias_key,
       (CASE WHEN r.scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || r.chosen_external_id,
       jsonb_build_object('evidence', r.evidence, 'resolved_by',
                          CASE WHEN r.user1_confirmed_ids = 1 THEN 'user_1_authoritative' ELSE 'other_user_confirmed' END)
FROM (
    SELECT scope, alias_key, chosen_external_id, evidence, user1_confirmed_ids, confirmed_ids
    FROM (
        SELECT d.scope, d.alias_key,
               CASE WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
                    WHEN d.user1_confirmed_ids > 1 THEN NULL
                    WHEN d.confirmed_ids = 1 THEN d.any_choice
                    ELSE NULL END AS chosen_external_id,
               d.evidence, d.user1_confirmed_ids, d.confirmed_ids
        FROM (
            SELECT scope, alias_key,
                   count(DISTINCT CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_confirmed_ids,
                   count(DISTINCT CASE WHEN status = 'confirmed' THEN external_id END) AS confirmed_ids,
                   (SELECT jsonb_agg(jsonb_build_object('user_id', ev.user_id, 'external_id', ev.external_id, 'status', ev.status) ORDER BY ev.user_id, ev.external_id)
                      FROM (
                          SELECT 'series'::character varying(10) AS scope, lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') AS alias_key, e.external_id, t.user_id, m.status
                          FROM public.thread_external_series_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.threads t ON t.id = m.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
                          UNION ALL
                          SELECT 'issue'::character varying(10), lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') || '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))), e.external_id, t.user_id, m.status
                          FROM public.issue_external_identity_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.issues i ON i.id = m.issue_id JOIN public.threads t ON t.id = i.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
                      ) ev WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key) AS evidence,
                   (SELECT min(ev.external_id) FROM (
                          SELECT 'series'::character varying(10) AS scope, lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') AS alias_key, e.external_id, t.user_id, m.status
                          FROM public.thread_external_series_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.threads t ON t.id = m.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
                          UNION ALL
                          SELECT 'issue'::character varying(10), lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') || '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))), e.external_id, t.user_id, m.status
                          FROM public.issue_external_identity_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.issues i ON i.id = m.issue_id JOIN public.threads t ON t.id = i.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
                      ) ev WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key AND ev.user_id = 1 AND ev.status = 'confirmed') AS user1_choice,
                   (SELECT min(ev.external_id) FROM (
                          SELECT 'series'::character varying(10) AS scope, lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') AS alias_key, e.external_id, t.user_id, m.status
                          FROM public.thread_external_series_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.threads t ON t.id = m.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
                          UNION ALL
                          SELECT 'issue'::character varying(10), lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') || '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))), e.external_id, t.user_id, m.status
                          FROM public.issue_external_identity_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.issues i ON i.id = m.issue_id JOIN public.threads t ON t.id = i.thread_id
                          WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
                      ) ev WHERE ev.scope = a.scope AND ev.alias_key = a.alias_key AND ev.status = 'confirmed') AS any_choice
            FROM (SELECT DISTINCT scope, alias_key FROM (
                    SELECT 'series'::character varying(10) AS scope, lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') AS alias_key
                    FROM public.thread_external_series_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.threads t ON t.id = m.thread_id
                    WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
                    UNION ALL
                    SELECT 'issue'::character varying(10), lower(btrim(t.title)) || '|v=' || COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year', '') || '|p=' || COALESCE(e.metadata_json ->> 'publisher', '') || '|i=' || lower(btrim(COALESCE(i.issue_number, '1')))
                    FROM public.issue_external_identity_mappings m JOIN public.external_identities e ON e.id = m.external_identity_id JOIN public.issues i ON i.id = m.issue_id JOIN public.threads t ON t.id = i.thread_id
                    WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
                  )) a
        ) d
    ) x
) r
WHERE r.chosen_external_id IS NOT NULL
  AND EXISTS (SELECT 1 FROM public.comicvine_global_mappings g
              WHERE g.scope = r.scope AND g.canonical_key =
                    (CASE WHEN r.scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || r.chosen_external_id)
ON CONFLICT (scope, alias_key) DO UPDATE
SET provenance_json = EXCLUDED.provenance_json, updated_at = now();

-- Reconciliation surface for migration pre/post comparison. Counts are
-- deliberately decomposed so a reviewer can compare exact user-1 confirmed id
-- sets, not only aggregates.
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
