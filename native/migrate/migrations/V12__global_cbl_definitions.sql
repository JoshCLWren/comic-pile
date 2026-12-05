-- #6202: global canonical CBL definitions and personal reader adoptions.
--
-- A Reading List definition is shared: one canonical row per logical CBL,
-- referenced by every reader who adopts it. Personal participation (adoption,
-- read state, ratings, queue position and overlap decisions) stays attached to
-- the reader. The legacy per-user rows are retained as adoption/participation
-- records and as stable references for URLs, receipts and replacement snapshots;
-- this migration never deletes or rewrites them.
--
-- The migration is transactional and repeatable: `migrate_global_cbl_definitions()`
-- is idempotent so a retried deployment or a post-seed reconciliation in tests
-- cannot duplicate definitions, entries or adoptions.

CREATE TABLE public.global_cbl_lists (
    id bigserial NOT NULL,
    definition_key character varying(255) NOT NULL,
    source_list_id integer,
    name character varying(200) NOT NULL,
    description text,
    mode character varying(6) DEFAULT 'loose'::character varying NOT NULL,
    revision integer DEFAULT 1 NOT NULL,
    author_user_id integer NOT NULL,
    provenance_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    -- Immutable pre-migration authored sequence/evidence, captured by the
    -- migration so reconciliation compares against a snapshot that later edits
    -- cannot move (F8).
    migration_snapshot_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT global_cbl_lists_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_key UNIQUE (definition_key),
    CONSTRAINT ck_global_cbl_mode CHECK (((mode)::text = ANY ((ARRAY['strict'::character varying, 'loose'::character varying])::text[]))),
    CONSTRAINT ck_global_cbl_revision CHECK (revision > 0)
);

CREATE TABLE public.global_cbl_entries (
    id bigserial NOT NULL,
    global_list_id bigint NOT NULL,
    position integer NOT NULL,
    identity_key character varying(255) NOT NULL,
    canonical_identity_id integer,
    legacy_issue_id integer,
    series_name character varying(500) NOT NULL,
    issue_number character varying(100) NOT NULL,
    is_checkpoint boolean DEFAULT false NOT NULL,
    checkpoint_target_issue_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    checkpoint_target_keys jsonb DEFAULT '[]'::jsonb NOT NULL,
    gate character varying(14) DEFAULT 'none'::character varying NOT NULL,
    skipped boolean DEFAULT false NOT NULL,
    CONSTRAINT global_cbl_entries_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_entry_position UNIQUE (global_list_id, position),
    CONSTRAINT ck_global_cbl_entry_gate CHECK (((gate)::text = ANY ((ARRAY['none'::character varying, 'hold'::character varying, 'after_previous'::character varying])::text[]))),
    CONSTRAINT ck_global_cbl_entry_position CHECK (position > 0)
);

CREATE TABLE public.global_cbl_source_links (
    id bigserial NOT NULL,
    global_list_id bigint NOT NULL,
    cbl_source_list_id integer NOT NULL,
    source_revision_sha character varying(64) NOT NULL,
    source_content_hash character varying(64) NOT NULL,
    list_version integer DEFAULT 0 NOT NULL,
    selections_json jsonb,
    overlap_decisions_json jsonb,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT global_cbl_source_links_pkey PRIMARY KEY (id),
    -- One link per (source list, global definition): a source may back more than
    -- one preserved user-1 customization, so the source list alone is not unique.
    CONSTRAINT uq_global_cbl_source_link UNIQUE (global_list_id, cbl_source_list_id)
);

CREATE TABLE public.global_cbl_adoptions (
    user_id integer NOT NULL,
    global_list_id bigint NOT NULL,
    adopted_at timestamp with time zone NOT NULL,
    legacy_list_id integer,
    CONSTRAINT global_cbl_adoptions_pkey PRIMARY KEY (user_id, global_list_id),
    CONSTRAINT uq_global_cbl_legacy_list UNIQUE (legacy_list_id)
);

-- Durable reader-specific references for authored entries that cannot yet be
-- resolved to one of the reader's own issues. Deliberately not an `issues` FK:
-- a definition never falls back to another reader's issue, and an unresolved
-- reference survives until #6201 can map the reader's own issue.
CREATE TABLE public.global_cbl_reader_pending_entries (
    user_id integer NOT NULL,
    global_list_id bigint NOT NULL,
    position integer NOT NULL,
    identity_key character varying(255) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    CONSTRAINT global_cbl_reader_pending_entries_pkey PRIMARY KEY (user_id, global_list_id, position),
    CONSTRAINT ck_global_cbl_pending_position CHECK (position > 0),
    CONSTRAINT global_cbl_reader_pending_user_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE,
    CONSTRAINT global_cbl_reader_pending_list_fkey FOREIGN KEY (global_list_id) REFERENCES public.global_cbl_lists(id) ON DELETE CASCADE
);

CREATE INDEX ix_global_cbl_pending_user_list
    ON public.global_cbl_reader_pending_entries USING btree (user_id, global_list_id);

CREATE TABLE public.global_cbl_conflicts (
    id bigserial NOT NULL,
    logical_key character varying(255) NOT NULL,
    definition_key character varying(255) NOT NULL,
    user_id integer NOT NULL,
    legacy_list_id integer NOT NULL,
    fingerprint character varying(32) NOT NULL,
    evidence_json jsonb NOT NULL,
    recorded_at timestamp with time zone NOT NULL,
    CONSTRAINT global_cbl_conflicts_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_conflict_list UNIQUE (legacy_list_id)
);

CREATE INDEX ix_global_cbl_entries_identity ON public.global_cbl_entries USING btree (identity_key);
CREATE INDEX ix_global_cbl_entries_canonical ON public.global_cbl_entries USING btree (canonical_identity_id);
CREATE INDEX ix_global_cbl_adoptions_list ON public.global_cbl_adoptions USING btree (global_list_id);

ALTER TABLE public.global_cbl_lists
    ADD CONSTRAINT global_cbl_lists_author_fkey FOREIGN KEY (author_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;
ALTER TABLE public.global_cbl_lists
    ADD CONSTRAINT global_cbl_lists_source_fkey FOREIGN KEY (source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE SET NULL;
ALTER TABLE public.global_cbl_entries
    ADD CONSTRAINT global_cbl_entries_list_fkey FOREIGN KEY (global_list_id) REFERENCES public.global_cbl_lists(id) ON DELETE CASCADE;
ALTER TABLE public.global_cbl_entries
    ADD CONSTRAINT global_cbl_entries_identity_fkey FOREIGN KEY (canonical_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;
ALTER TABLE public.global_cbl_entries
    ADD CONSTRAINT global_cbl_entries_legacy_issue_fkey FOREIGN KEY (legacy_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;
ALTER TABLE public.global_cbl_source_links
    ADD CONSTRAINT global_cbl_source_links_list_fkey FOREIGN KEY (global_list_id) REFERENCES public.global_cbl_lists(id) ON DELETE CASCADE;
ALTER TABLE public.global_cbl_source_links
    ADD CONSTRAINT global_cbl_source_links_source_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE;
ALTER TABLE public.global_cbl_adoptions
    ADD CONSTRAINT global_cbl_adoptions_user_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE public.global_cbl_adoptions
    ADD CONSTRAINT global_cbl_adoptions_list_fkey FOREIGN KEY (global_list_id) REFERENCES public.global_cbl_lists(id) ON DELETE CASCADE;
ALTER TABLE public.global_cbl_adoptions
    ADD CONSTRAINT global_cbl_adoptions_legacy_fkey FOREIGN KEY (legacy_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;
ALTER TABLE public.global_cbl_conflicts
    ADD CONSTRAINT global_cbl_conflicts_user_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

-- One row per legacy definition, with a canonical identity for each ordered
-- comic when the reader's issue has a confirmed ComicVine identity. Unresolved
-- rows keep their local issue id and evidence; #6201 may resolve them later
-- without dropping them from the authored sequence.
CREATE OR REPLACE FUNCTION public.migrate_global_cbl_definitions() RETURNS void
    LANGUAGE plpgsql AS $migration$
BEGIN
    CREATE TEMP TABLE IF NOT EXISTS global_cbl_legacy_fingerprints (
        list_id integer PRIMARY KEY,
        user_id integer NOT NULL,
        name character varying(200) NOT NULL,
        description text,
        mode character varying(6) NOT NULL,
        source_list_id integer,
        fingerprint character varying(32) NOT NULL,
        definition_key character varying(255) NOT NULL
    ) ON COMMIT DROP;
    TRUNCATE TABLE global_cbl_legacy_fingerprints;

    INSERT INTO global_cbl_legacy_fingerprints
        (list_id, user_id, name, description, mode, source_list_id, fingerprint, definition_key)
    SELECT base.list_id, base.user_id, base.name, base.description, base.mode,
           base.source_list_id, base.fingerprint,
           CASE
               WHEN base.source_list_id IS NULL THEN 'custom:' || base.fingerprint
               ELSE 'source:' || base.source_list_id::text || ':' || base.fingerprint
           END
    FROM (
        SELECT l.id AS list_id, l.user_id, l.name, l.description, l.mode,
               sl.cbl_source_list_id AS source_list_id,
               md5(
                   l.mode || '|' || COALESCE(string_agg(
                       e.position::text || ':' ||
                       COALESCE('ext:' || ext.external_identity_id::text, 'issue:' || e.issue_id::text) || ':' ||
                       e.gate || ':' || e.is_checkpoint::text || ':' ||
                       COALESCE(e.checkpoint_target_issue_ids::text, '[]')
                       , '|' ORDER BY e.position), '')
               ) AS fingerprint
        FROM public.custom_cbl_lists l
        LEFT JOIN public.custom_cbl_source_links sl ON sl.custom_cbl_list_id = l.id
        LEFT JOIN public.custom_cbl_entries e ON e.list_id = l.id
        LEFT JOIN LATERAL (
            SELECT ei.id AS external_identity_id
            FROM public.issue_external_identity_mappings m
            JOIN public.external_identities ei ON ei.id = m.external_identity_id
            WHERE m.issue_id = e.issue_id
              AND m.status = 'confirmed'
              AND ei.provider = 'comicvine'
              AND ei.entity_type = 'issue'
            ORDER BY m.id
            LIMIT 1
        ) ext ON true
        GROUP BY l.id, l.user_id, l.name, l.description, l.mode, sl.cbl_source_list_id
    ) base;

    -- A source-backed canonical definition is keyed by its durable source
    -- identity (`source:<id>`), not by a content hash, so a source revision
    -- updates the same definition instead of creating a second one. Distinct
    -- user-1 customizations of one source keep a deterministic `:v:<hash>`
    -- suffix and therefore stay separate, linked definitions.
    WITH grouped AS (
        SELECT source_list_id, fingerprint,
               min(CASE WHEN user_id = 1 THEN 0 ELSE 1 END) AS precedence,
               min(list_id) AS first_list
        FROM global_cbl_legacy_fingerprints
        WHERE source_list_id IS NOT NULL
        GROUP BY source_list_id, fingerprint
    ), ranked AS (
        SELECT source_list_id, fingerprint,
               row_number() OVER (
                   PARTITION BY source_list_id
                   ORDER BY precedence, first_list
               ) AS rn
        FROM grouped
    )
    UPDATE global_cbl_legacy_fingerprints f
    SET definition_key = CASE
            WHEN r.rn = 1 THEN 'source:' || f.source_list_id::text
            ELSE 'source:' || f.source_list_id::text || ':v:' || f.fingerprint
        END
    FROM ranked r
    WHERE f.source_list_id = r.source_list_id
      AND f.fingerprint = r.fingerprint;

    -- User 1 is authoritative for equivalent definitions, independent of
    -- insertion order. Distinct fingerprints (including distinct user 1
    -- customizations of one source) stay distinct definitions; title is never
    -- used as an identity.
    INSERT INTO public.global_cbl_lists
        (definition_key, source_list_id, name, description, mode, author_user_id,
         provenance_json, created_at, updated_at)
    SELECT f.definition_key, f.source_list_id, f.name, f.description, f.mode, f.user_id,
           jsonb_build_object(
               'migrated_by', 'V12',
               'fingerprint', f.fingerprint,
               'authoritative_user_id', f.user_id,
               'logical_key', CASE WHEN f.source_list_id IS NULL
                   THEN 'custom' ELSE 'source:' || f.source_list_id::text END
           ),
           NOW(), NOW()
    FROM (
        SELECT f.*, row_number() OVER (
            PARTITION BY f.definition_key
            ORDER BY CASE WHEN f.user_id = 1 THEN 0 ELSE 1 END, f.list_id
        ) AS chosen
        FROM global_cbl_legacy_fingerprints f
    ) f
    WHERE f.chosen = 1
    ON CONFLICT (definition_key) DO NOTHING;

    INSERT INTO public.global_cbl_entries
        (global_list_id, position, identity_key, canonical_identity_id, legacy_issue_id,
         series_name, issue_number, is_checkpoint, checkpoint_target_issue_ids,
         checkpoint_target_keys, gate, skipped)
    SELECT g.id, e.position,
           COALESCE('ext:' || ext.external_identity_id::text, 'issue:' || e.issue_id::text),
           ext.external_identity_id, e.issue_id,
           COALESCE(t.title, 'Unknown series'), i.issue_number,
           e.is_checkpoint, COALESCE(e.checkpoint_target_issue_ids::jsonb, '[]'::jsonb),
           COALESCE((
               SELECT jsonb_agg(
                          COALESCE('ext:' || target_ext.external_identity_id::text,
                                   'issue:' || target.issue_id::text)
                          ORDER BY target.position)
               FROM public.custom_cbl_entries target
               LEFT JOIN LATERAL (
                   SELECT ei.id AS external_identity_id
                   FROM public.issue_external_identity_mappings m
                   JOIN public.external_identities ei ON ei.id = m.external_identity_id
                   WHERE m.issue_id = target.issue_id AND m.status = 'confirmed'
                     AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
                   ORDER BY m.id LIMIT 1
               ) target_ext ON true
               WHERE target.list_id = l.id
                 AND target.issue_id = ANY (
                     SELECT json_array_elements_text(e.checkpoint_target_issue_ids)::integer)
           ), '[]'::jsonb),
           e.gate, e.skipped
    FROM global_cbl_legacy_fingerprints f
    JOIN (
        SELECT list_id, row_number() OVER (
            PARTITION BY definition_key
            ORDER BY CASE WHEN user_id = 1 THEN 0 ELSE 1 END, list_id
        ) AS chosen
        FROM global_cbl_legacy_fingerprints
    ) picks ON picks.list_id = f.list_id AND picks.chosen = 1
    JOIN public.global_cbl_lists g ON g.definition_key = f.definition_key
    JOIN public.custom_cbl_lists l ON l.id = f.list_id
    JOIN public.custom_cbl_entries e ON e.list_id = l.id
    JOIN public.issues i ON i.id = e.issue_id
    JOIN public.threads t ON t.id = i.thread_id
    LEFT JOIN LATERAL (
        SELECT ei.id AS external_identity_id
        FROM public.issue_external_identity_mappings m
        JOIN public.external_identities ei ON ei.id = m.external_identity_id
        WHERE m.issue_id = e.issue_id AND m.status = 'confirmed'
          AND ei.provider = 'comicvine' AND ei.entity_type = 'issue'
        ORDER BY m.id LIMIT 1
    ) ext ON true
    WHERE NOT EXISTS (SELECT 1 FROM public.global_cbl_entries existing
                      WHERE existing.global_list_id = g.id AND existing.position = e.position);

    INSERT INTO public.global_cbl_source_links
        (global_list_id, cbl_source_list_id, source_revision_sha, source_content_hash,
         list_version, selections_json, overlap_decisions_json, created_at, updated_at)
    SELECT g.id, sl.cbl_source_list_id, sl.source_revision_sha, sl.source_content_hash,
           sl.list_version, sl.selections_json, sl.overlap_decisions_json, NOW(), NOW()
    FROM public.custom_cbl_source_links sl
    JOIN global_cbl_legacy_fingerprints f ON f.list_id = sl.custom_cbl_list_id
    JOIN public.global_cbl_lists g ON g.definition_key = f.definition_key
    JOIN (
        SELECT list_id FROM (
            SELECT list_id, row_number() OVER (
                PARTITION BY definition_key
                ORDER BY CASE WHEN user_id = 1 THEN 0 ELSE 1 END, list_id
            ) AS chosen
            FROM global_cbl_legacy_fingerprints
        ) ranked WHERE ranked.chosen = 1
    ) picks ON picks.list_id = sl.custom_cbl_list_id
    ON CONFLICT (global_list_id, cbl_source_list_id) DO NOTHING;

    INSERT INTO public.global_cbl_adoptions (user_id, global_list_id, adopted_at, legacy_list_id)
    SELECT f.user_id, g.id, l.created_at, l.id
    FROM global_cbl_legacy_fingerprints f
    JOIN public.global_cbl_lists g ON g.definition_key = f.definition_key
    JOIN public.custom_cbl_lists l ON l.id = f.list_id
    ON CONFLICT DO NOTHING;

    -- Capture the immutable pre-migration authored sequence once. Later edits
    -- propagate into participation lists, so reconciliation must compare the
    -- live definition against this snapshot, never against a mutable copy that
    -- moves with the edit.
    UPDATE public.global_cbl_lists g
    SET migration_snapshot_json = jsonb_build_object(
        'identity_sequence', COALESCE((
            SELECT string_agg(e.identity_key, '>' ORDER BY e.position)
            FROM public.global_cbl_entries e WHERE e.global_list_id = g.id), ''),
        'entry_count', (SELECT count(*)::int
                        FROM public.global_cbl_entries e WHERE e.global_list_id = g.id),
        'authoritative_user_id', g.author_user_id,
        'captured_at', NOW()
    )
    WHERE g.migration_snapshot_json = '{}'::jsonb;

    -- Keep a durable reader-specific reference for every authored entry that
    -- cannot yet resolve to that reader's own issue. Never point at the
    -- author's issue.
    INSERT INTO public.global_cbl_reader_pending_entries
        (user_id, global_list_id, position, identity_key, created_at)
    SELECT a.user_id, ge.global_list_id, ge.position, ge.identity_key, NOW()
    FROM public.global_cbl_adoptions a
    JOIN public.global_cbl_entries ge ON ge.global_list_id = a.global_list_id
    WHERE (ge.canonical_identity_id IS NOT NULL OR ge.legacy_issue_id IS NOT NULL)
      AND NOT EXISTS (
          SELECT 1
          FROM public.issue_external_identity_mappings m
          JOIN public.issues i ON i.id = m.issue_id
          JOIN public.threads t ON t.id = i.thread_id
          WHERE m.external_identity_id = ge.canonical_identity_id
            AND m.status = 'confirmed'
            AND t.user_id = a.user_id
      )
      AND NOT EXISTS (
          SELECT 1
          FROM public.issues i
          JOIN public.threads t ON t.id = i.thread_id
          WHERE i.id = ge.legacy_issue_id AND t.user_id = a.user_id
      )
    ON CONFLICT DO NOTHING;

    INSERT INTO public.global_cbl_conflicts
        (logical_key, definition_key, user_id, legacy_list_id, fingerprint, evidence_json, recorded_at)
    SELECT CASE WHEN f.source_list_id IS NULL THEN 'custom'
                ELSE 'source:' || f.source_list_id::text END,
           f.definition_key, f.user_id, f.list_id, f.fingerprint,
           jsonb_build_object('name', f.name, 'mode', f.mode, 'user_id', f.user_id), NOW()
    FROM (
        SELECT f.*, row_number() OVER (
            PARTITION BY f.definition_key
            ORDER BY CASE WHEN f.user_id = 1 THEN 0 ELSE 1 END, f.list_id
        ) AS chosen
        FROM global_cbl_legacy_fingerprints f
    ) f
    WHERE f.chosen > 1
    ON CONFLICT (legacy_list_id) DO NOTHING;
END;
$migration$;

SELECT public.migrate_global_cbl_definitions();

-- Source-aware update: a synced source revision updates the canonical
-- `source:<id>` definition and its provenance in place instead of creating a
-- second definition keyed by the new content hash.
CREATE OR REPLACE FUNCTION public.refresh_global_cbl_source_definition(
    p_source_list_id integer,
    p_source_revision_sha text,
    p_source_content_hash text
) RETURNS void
    LANGUAGE plpgsql AS $refresh$
DECLARE
    v_changed boolean;
BEGIN
    SELECT EXISTS (
        SELECT 1
        FROM public.global_cbl_source_links sl
        JOIN public.global_cbl_lists g ON g.id = sl.global_list_id
        WHERE sl.cbl_source_list_id = p_source_list_id
          AND g.definition_key = 'source:' || p_source_list_id::text
          AND sl.source_content_hash IS DISTINCT FROM p_source_content_hash
    ) INTO v_changed;

    UPDATE public.global_cbl_source_links sl
    SET source_revision_sha = p_source_revision_sha,
        source_content_hash = p_source_content_hash,
        updated_at = NOW()
    FROM public.global_cbl_lists g
    WHERE sl.global_list_id = g.id
      AND sl.cbl_source_list_id = p_source_list_id
      AND g.definition_key = 'source:' || p_source_list_id::text;

    IF v_changed THEN
        UPDATE public.global_cbl_lists g
        SET revision = g.revision + 1,
            provenance_json = g.provenance_json || jsonb_build_object(
                'source_revision_sha', p_source_revision_sha,
                'source_content_hash', p_source_content_hash),
            updated_at = NOW()
        WHERE g.definition_key = 'source:' || p_source_list_id::text;
    END IF;
END;
$refresh$;

-- Identity-level reconciliation: one row per global definition with the
-- immutable pre-migration sequence, the current sequence, source provenance and
-- live personal-state counts. `sequence_changed` is not tautological: it
-- compares the live definition with the captured snapshot.
CREATE OR REPLACE VIEW public.global_cbl_reconciliation AS
SELECT g.definition_key,
       g.name,
       g.mode,
       g.revision,
       g.source_list_id,
       g.author_user_id,
       (SELECT count(*)::int FROM public.global_cbl_entries e WHERE e.global_list_id = g.id) AS entry_count,
       (SELECT count(*)::int FROM public.global_cbl_adoptions a WHERE a.global_list_id = g.id) AS adoption_count,
       (SELECT string_agg(e.identity_key, '>' ORDER BY e.position)
        FROM public.global_cbl_entries e WHERE e.global_list_id = g.id) AS identity_sequence,
       COALESCE(g.migration_snapshot_json->>'identity_sequence', '') AS migration_identity_sequence,
       COALESCE(
           (SELECT string_agg(e.identity_key, '>' ORDER BY e.position)
            FROM public.global_cbl_entries e WHERE e.global_list_id = g.id),
           ''
       ) IS DISTINCT FROM COALESCE(g.migration_snapshot_json->>'identity_sequence', '')
           AS sequence_changed,
       (SELECT sl.cbl_source_list_id FROM public.global_cbl_source_links sl
        WHERE sl.global_list_id = g.id ORDER BY sl.id LIMIT 1) AS source_link_id,
       (SELECT sl.source_content_hash FROM public.global_cbl_source_links sl
        WHERE sl.global_list_id = g.id ORDER BY sl.id LIMIT 1) AS source_content_hash
FROM public.global_cbl_lists g;
