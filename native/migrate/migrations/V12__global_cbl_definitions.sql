-- #6287: shared global CBL definition layer + transactional idempotent backfill.
--
-- Creates a global definition catalog for Reading Lists, backfills every existing
-- custom_cbl_lists row as a personal adoption of a shared definition, and keeps
-- legacy rows intact as stable-reference records. Personal state (skipped entries,
-- overlap decisions, read history, ratings, queue position, exclusions) never
-- enters the shared definition.

CREATE TABLE IF NOT EXISTS public.global_cbl_definitions (
    id integer NOT NULL,
    definition_key text NOT NULL,
    name character varying(200) NOT NULL,
    description text,
    mode character varying(6) NOT NULL DEFAULT 'loose',
    authority_user_id integer NOT NULL,
    authority_custom_cbl_list_id integer NOT NULL,
    source_cbl_source_list_id integer,
    source_revision_sha character varying(64),
    source_content_hash character varying(64),
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definitions_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_key UNIQUE (definition_key),
    CONSTRAINT ck_global_cbl_definitions_mode CHECK (((mode)::text = ANY (ARRAY[('strict'::character varying)::text, ('loose'::character varying)::text])))
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definitions_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definitions_id_seq OWNED BY public.global_cbl_definitions.id;
ALTER TABLE ONLY public.global_cbl_definitions
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definitions_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_entries (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    "position" integer NOT NULL,
    issue_id integer,
    external_issue_identity_id integer,
    is_checkpoint boolean NOT NULL DEFAULT false,
    checkpoint_target_issue_ids json NOT NULL DEFAULT '[]'::json,
    gate character varying(14) NOT NULL DEFAULT 'none',
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definition_entries_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_entry_position UNIQUE (definition_id, "position"),
    CONSTRAINT ck_global_cbl_definition_entries_gate CHECK (((gate)::text = ANY (ARRAY[('none'::character varying)::text, ('hold'::character varying)::text, ('after_previous'::character varying)::text])))
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definition_entries_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definition_entries_id_seq OWNED BY public.global_cbl_definition_entries.id;
ALTER TABLE ONLY public.global_cbl_definition_entries
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_entries_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_source_links (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    cbl_source_list_id integer NOT NULL,
    source_revision_sha character varying(64) NOT NULL,
    source_content_hash character varying(64) NOT NULL,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definition_source_links_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_source_link UNIQUE (definition_id, cbl_source_list_id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definition_source_links_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definition_source_links_id_seq OWNED BY public.global_cbl_definition_source_links.id;
ALTER TABLE ONLY public.global_cbl_definition_source_links
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_source_links_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_adoptions (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    user_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    adopted_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definition_adoptions_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_adoption_list UNIQUE (custom_cbl_list_id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definition_adoptions_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definition_adoptions_id_seq OWNED BY public.global_cbl_definition_adoptions.id;
ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_adoptions_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_unresolved_references (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    custom_cbl_list_id integer,
    "position" integer NOT NULL,
    external_issue_identity_id integer,
    external_series_identity_id integer,
    series_name text,
    issue_number text,
    volume_year integer,
    publication_year integer,
    evidence_json jsonb NOT NULL DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definition_unresolved_references_pkey PRIMARY KEY (id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definition_unresolved_references_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definition_unresolved_references_id_seq OWNED BY public.global_cbl_definition_unresolved_references.id;
ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_unresolved_references_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_definition_conflicts (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    losing_custom_cbl_list_id integer NOT NULL,
    winning_custom_cbl_list_id integer NOT NULL,
    reason text NOT NULL,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_definition_conflicts_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_definition_conflict UNIQUE (definition_id, losing_custom_cbl_list_id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_definition_conflicts_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_definition_conflicts_id_seq OWNED BY public.global_cbl_definition_conflicts.id;
ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_conflicts_id_seq'::regclass);

CREATE TABLE IF NOT EXISTS public.global_cbl_migration_snapshots (
    id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    user_id integer NOT NULL,
    definition_key text NOT NULL,
    snapshot_json jsonb NOT NULL,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT global_cbl_migration_snapshots_pkey PRIMARY KEY (id),
    CONSTRAINT uq_global_cbl_migration_snapshot_list UNIQUE (custom_cbl_list_id)
);

CREATE SEQUENCE IF NOT EXISTS public.global_cbl_migration_snapshots_id_seq
    AS integer START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1;
ALTER SEQUENCE public.global_cbl_migration_snapshots_id_seq OWNED BY public.global_cbl_migration_snapshots.id;
ALTER TABLE ONLY public.global_cbl_migration_snapshots
    ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_migration_snapshots_id_seq'::regclass);

-- Foreign keys (idempotent via DO blocks).
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definitions_authority_user_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definitions
            ADD CONSTRAINT global_cbl_definitions_authority_user_id_fkey
            FOREIGN KEY (authority_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definitions_authority_custom_cbl_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definitions
            ADD CONSTRAINT global_cbl_definitions_authority_custom_cbl_list_id_fkey
            FOREIGN KEY (authority_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definitions_source_cbl_source_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definitions
            ADD CONSTRAINT global_cbl_definitions_source_cbl_source_list_id_fkey
            FOREIGN KEY (source_cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE RESTRICT;
    END IF;
END $$;
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_entries_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_entries
            ADD CONSTRAINT global_cbl_definition_entries_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_entries_issue_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_entries
            ADD CONSTRAINT global_cbl_definition_entries_issue_id_fkey
            FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_entries_external_issue_identity_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_entries
            ADD CONSTRAINT global_cbl_definition_entries_external_issue_identity_id_fkey
            FOREIGN KEY (external_issue_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_source_links_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_source_links
            ADD CONSTRAINT global_cbl_definition_source_links_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_source_links_cbl_source_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_source_links
            ADD CONSTRAINT global_cbl_definition_source_links_cbl_source_list_id_fkey
            FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_adoptions_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_adoptions
            ADD CONSTRAINT global_cbl_definition_adoptions_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_adoptions_user_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_adoptions
            ADD CONSTRAINT global_cbl_definition_adoptions_user_id_fkey
            FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_adoptions_custom_cbl_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_adoptions
            ADD CONSTRAINT global_cbl_definition_adoptions_custom_cbl_list_id_fkey
            FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_unresolved_refs_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
            ADD CONSTRAINT global_cbl_definition_unresolved_refs_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_unresolved_refs_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
            ADD CONSTRAINT global_cbl_definition_unresolved_refs_list_id_fkey
            FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_unresolved_refs_issue_identity_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
            ADD CONSTRAINT global_cbl_definition_unresolved_refs_issue_identity_fkey
            FOREIGN KEY (external_issue_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_unresolved_refs_series_identity_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
            ADD CONSTRAINT global_cbl_definition_unresolved_refs_series_identity_fkey
            FOREIGN KEY (external_series_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_conflicts_definition_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_conflicts
            ADD CONSTRAINT global_cbl_definition_conflicts_definition_id_fkey
            FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_conflicts_losing_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_conflicts
            ADD CONSTRAINT global_cbl_definition_conflicts_losing_list_id_fkey
            FOREIGN KEY (losing_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_definition_conflicts_winning_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_definition_conflicts
            ADD CONSTRAINT global_cbl_definition_conflicts_winning_list_id_fkey
            FOREIGN KEY (winning_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_cbl_migration_snapshots_custom_cbl_list_id_fkey') THEN
        ALTER TABLE ONLY public.global_cbl_migration_snapshots
            ADD CONSTRAINT global_cbl_migration_snapshots_custom_cbl_list_id_fkey
            FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;
    END IF;
END $$;

CREATE INDEX IF NOT EXISTS ix_global_cbl_definition_entries_definition
    ON public.global_cbl_definition_entries (definition_id, "position");
CREATE INDEX IF NOT EXISTS ix_global_cbl_definition_adoptions_definition
    ON public.global_cbl_definition_adoptions (definition_id);
CREATE INDEX IF NOT EXISTS ix_global_cbl_definition_adoptions_user
    ON public.global_cbl_definition_adoptions (user_id);
CREATE INDEX IF NOT EXISTS ix_global_cbl_definition_unresolved_definition
    ON public.global_cbl_definition_unresolved_references (definition_id, "position");
CREATE INDEX IF NOT EXISTS ix_global_cbl_migration_snapshots_definition_key
    ON public.global_cbl_migration_snapshots (definition_key);
