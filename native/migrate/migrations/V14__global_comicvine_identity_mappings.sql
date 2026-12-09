-- #6516 (child of #6201): global canonical ComicVine mapping layer, schema only.
--
-- Creates the global series/issue mapping tables independent of any user's
-- thread/issue rows, following the shape of the V12/V13 global CBL definition
-- layer. Each mapping is keyed by an edition-aware canonical identity
-- (publisher + volume/run + issue number, including annuals/specials/
-- suffixes/variants; never title or number alone) and points at the existing
-- global external_identities row through the V12/V13 identity key scheme
-- (`identity:<provider>:<entity_type>:<external_id>`). A conflicts table
-- retains competing evidence for one canonical identity, and personal
-- threads/issues get explicit nullable references to the canonical mapping.
--
-- Schema only: no backfill and no reader change in this child. Every statement
-- is idempotent (IF NOT EXISTS / guarded constraint adds / CREATE OR REPLACE /
-- DROP TRIGGER IF EXISTS), so re-running the file on an already-migrated
-- database is a no-op.

CREATE TABLE IF NOT EXISTS public.global_comicvine_series_mappings (
    id integer NOT NULL,
    -- V13 derivation of the referenced external_identities row
    -- ('identity:<provider>:<entity_type>:<external_id>'); enforced by
    -- public.enforce_global_comicvine_identity_key() further down.
    identity_key text NOT NULL,
    external_identity_id integer NOT NULL,
    edition_key text NOT NULL,
    publisher_key text NOT NULL,
    volume_key text NOT NULL,
    status character varying(20) NOT NULL DEFAULT 'candidate'::character varying,
    provenance_source character varying(100),
    confidence double precision,
    evidence_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_comicvine_series_mappings_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_comicvine_series_identity_key UNIQUE (identity_key),
    CONSTRAINT uq_global_comicvine_series_external_identity UNIQUE (external_identity_id),
    CONSTRAINT uq_global_comicvine_series_edition_key UNIQUE (edition_key),
    CONSTRAINT ck_global_comicvine_series_status CHECK (((status)::text = ANY (ARRAY[('unresolved'::character varying)::text, ('candidate'::character varying)::text, ('confirmed'::character varying)::text, ('rejected'::character varying)::text, ('deferred'::character varying)::text]))),
    CONSTRAINT ck_global_comicvine_series_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision))))
);

CREATE SEQUENCE IF NOT EXISTS public.global_comicvine_series_mappings_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_comicvine_series_mappings_id_seq OWNED BY public.global_comicvine_series_mappings.id;
ALTER TABLE ONLY public.global_comicvine_series_mappings
    ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_series_mappings_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_comicvine_issue_mappings (
    id integer NOT NULL,
    -- V13 derivation of the referenced external_identities row; enforced by
    -- public.enforce_global_comicvine_identity_key() further down.
    identity_key text NOT NULL,
    external_identity_id integer NOT NULL,
    edition_key text NOT NULL,
    series_mapping_id integer,
    publisher_key text NOT NULL,
    volume_key text NOT NULL,
    issue_number_key text NOT NULL,
    status character varying(20) NOT NULL DEFAULT 'candidate'::character varying,
    provenance_source character varying(100),
    confidence double precision,
    evidence_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_comicvine_issue_mappings_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_comicvine_issue_identity_key UNIQUE (identity_key),
    CONSTRAINT uq_global_comicvine_issue_external_identity UNIQUE (external_identity_id),
    CONSTRAINT uq_global_comicvine_issue_edition_key UNIQUE (edition_key),
    CONSTRAINT ck_global_comicvine_issue_status CHECK (((status)::text = ANY (ARRAY[('unresolved'::character varying)::text, ('candidate'::character varying)::text, ('confirmed'::character varying)::text, ('rejected'::character varying)::text, ('deferred'::character varying)::text]))),
    CONSTRAINT ck_global_comicvine_issue_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision))))
);

CREATE SEQUENCE IF NOT EXISTS public.global_comicvine_issue_mappings_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_comicvine_issue_mappings_id_seq OWNED BY public.global_comicvine_issue_mappings.id;
ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_issue_mappings_id_seq'::regclass);

-- Competing evidence for one canonical edition. The winning mapping is
-- referenced per kind (a polymorphic FK is not expressible). Those references
-- use ON DELETE RESTRICT, so a winning mapping cannot be deleted while it is
-- the resolved winner of a conflict. The CHECK constraint below requires
-- exactly one non-NULL winner of the correct kind (series or issue), ensuring
-- every conflict row has a live winner. `resolved_at` records the decision
-- timestamp. The losing claim keeps its external identity and evidence so
-- nothing is silently dropped.
CREATE TABLE IF NOT EXISTS public.global_comicvine_mapping_conflicts (
    id integer NOT NULL,
    mapping_kind character varying(10) NOT NULL,
    edition_key text NOT NULL,
    winning_series_mapping_id integer,
    winning_issue_mapping_id integer,
    competing_identity_key text NOT NULL,
    competing_external_identity_id integer NOT NULL,
    reason text NOT NULL,
    evidence_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    resolved_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_comicvine_mapping_conflicts_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_comicvine_mapping_conflict UNIQUE (mapping_kind, edition_key, competing_identity_key),
    CONSTRAINT ck_global_comicvine_conflict_kind CHECK (((mapping_kind)::text = ANY (ARRAY[('series'::character varying)::text, ('issue'::character varying)::text]))),
    CONSTRAINT ck_global_comicvine_conflict_winner CHECK (
        (mapping_kind = 'series' AND winning_series_mapping_id IS NOT NULL AND winning_issue_mapping_id IS NULL)
        OR (mapping_kind = 'issue' AND winning_issue_mapping_id IS NOT NULL AND winning_series_mapping_id IS NULL)
    )
);

CREATE SEQUENCE IF NOT EXISTS public.global_comicvine_mapping_conflicts_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_comicvine_mapping_conflicts_id_seq OWNED BY public.global_comicvine_mapping_conflicts.id;
ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_mapping_conflicts_id_seq'::regclass);

-- Foreign keys (idempotent via DO blocks).
DO $$
BEGIN
    -- The canonical mapping must not outlive the shared identity row it points
    -- at; the identity is the durable provider record.
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_series_ext_identity_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_series_mappings
            ADD CONSTRAINT global_comicvine_series_ext_identity_fkey
            FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_issue_ext_identity_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_issue_mappings
            ADD CONSTRAINT global_comicvine_issue_ext_identity_fkey
            FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
    -- An issue mapping may carry its canonical series edition; deleting the
    -- series mapping only clears the link, never the issue mapping.
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_issue_series_mapping_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_issue_mappings
            ADD CONSTRAINT global_comicvine_issue_series_mapping_fkey
            FOREIGN KEY (series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_conflict_series_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
            ADD CONSTRAINT global_comicvine_conflict_series_fkey
            FOREIGN KEY (winning_series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_conflict_issue_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
            ADD CONSTRAINT global_comicvine_conflict_issue_fkey
            FOREIGN KEY (winning_issue_mapping_id) REFERENCES public.global_comicvine_issue_mappings(id) ON DELETE RESTRICT;
    END IF;
    -- Competing evidence keeps its provider identity row.
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_conflict_competing_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
            ADD CONSTRAINT global_comicvine_conflict_competing_fkey
            FOREIGN KEY (competing_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
END $$;

-- The stored identity_key is a derivation of the referenced external_identities
-- row in the V12/V13 scheme ('identity:' || provider || ':' || entity_type ||
-- ':' || external_id), not a free-form label: the FK alone only proves the row
-- exists, so a writer could otherwise persist a key inconsistent with its own
-- FK target. PostgreSQL CHECK constraints and generated columns cannot
-- reference other tables, so the derivation is enforced by a BEFORE trigger on
-- both mapping tables. CREATE OR REPLACE FUNCTION and DROP TRIGGER IF EXISTS
-- keep the statement idempotent on rerun.
CREATE OR REPLACE FUNCTION public.enforce_global_comicvine_identity_key()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_derived text;
BEGIN
    SELECT 'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id
      INTO v_derived
      FROM public.external_identities ei
     WHERE ei.id = NEW.external_identity_id;
    IF v_derived IS NULL OR NEW.identity_key IS DISTINCT FROM v_derived THEN
        RAISE EXCEPTION
            'identity_key % is not the V13 derivation of external_identities id % (expected %)',
            NEW.identity_key, NEW.external_identity_id, COALESCE(v_derived, '<missing row>')
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_global_comicvine_series_identity_key
    ON public.global_comicvine_series_mappings;
CREATE TRIGGER trg_global_comicvine_series_identity_key
    BEFORE INSERT OR UPDATE
    ON public.global_comicvine_series_mappings
    FOR EACH ROW
    EXECUTE FUNCTION public.enforce_global_comicvine_identity_key();

DROP TRIGGER IF EXISTS trg_global_comicvine_issue_identity_key
    ON public.global_comicvine_issue_mappings;
CREATE TRIGGER trg_global_comicvine_issue_identity_key
    BEFORE INSERT OR UPDATE
    ON public.global_comicvine_issue_mappings
    FOR EACH ROW
    EXECUTE FUNCTION public.enforce_global_comicvine_identity_key();

-- Explicit references from personal rows to the canonical identity. Deleting a
-- personal thread/issue never touches the global mapping, and deleting a
-- global mapping only clears the personal reference (SET NULL), matching the
-- V12 global_cbl_definition_entries issue_id rule.
ALTER TABLE IF EXISTS public.threads
    ADD COLUMN IF NOT EXISTS global_series_mapping_id integer;
ALTER TABLE IF EXISTS public.issues
    ADD COLUMN IF NOT EXISTS global_issue_mapping_id integer;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'threads_global_series_mapping_fkey') THEN
        ALTER TABLE ONLY public.threads
            ADD CONSTRAINT threads_global_series_mapping_fkey
            FOREIGN KEY (global_series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'issues_global_issue_mapping_fkey') THEN
        ALTER TABLE ONLY public.issues
            ADD CONSTRAINT issues_global_issue_mapping_fkey
            FOREIGN KEY (global_issue_mapping_id) REFERENCES public.global_comicvine_issue_mappings(id) ON DELETE SET NULL;
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS ix_global_comicvine_issue_mappings_series
    ON public.global_comicvine_issue_mappings (series_mapping_id);
CREATE INDEX IF NOT EXISTS ix_global_comicvine_issue_mappings_publisher_volume
    ON public.global_comicvine_issue_mappings (publisher_key, volume_key);
CREATE INDEX IF NOT EXISTS ix_global_comicvine_series_mappings_publisher_volume
    ON public.global_comicvine_series_mappings (publisher_key, volume_key);
CREATE INDEX IF NOT EXISTS ix_global_comicvine_mapping_conflicts_edition
    ON public.global_comicvine_mapping_conflicts (mapping_kind, edition_key);
CREATE INDEX IF NOT EXISTS ix_threads_global_series_mapping
    ON public.threads (global_series_mapping_id);
CREATE INDEX IF NOT EXISTS ix_issues_global_issue_mapping
    ON public.issues (global_issue_mapping_id);
