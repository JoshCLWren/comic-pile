-- #7576 (part of #7575): typed tables for ComicVine data. Schema only.
--
-- Owner decision, 2026-12-20: ComicVine data lives once, in typed tables
-- filled at import, and user issues point at it. `external_identities.
-- metadata_json` stays only as an archive that no hot-path query reads.
-- This migration creates the tables empty. The normalize trigger and the
-- one-time backfill come in #7577, and readers move over after that.
--
-- Every typed row belongs to one ComicVine `external_identities` row and
-- goes away with it (`ON DELETE CASCADE`). `comicvine_entities` holds people,
-- characters, teams, story arcs and locations once each, keyed by kind and
-- ComicVine id. `comicvine_issue_entities` links an issue to those entities,
-- with one row per creator role.

CREATE TYPE public.comicvine_entity_kind AS ENUM (
    'person',
    'character',
    'team',
    'story_arc',
    'location'
);

CREATE TABLE public.comicvine_issues (
    external_identity_id integer PRIMARY KEY
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    comicvine_id bigint NOT NULL UNIQUE,
    volume_comicvine_id bigint,
    issue_number text,
    name text,
    cover_date date,
    store_date date,
    cover_image_url text,
    site_url text,
    description text,
    refreshed_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE public.comicvine_volumes (
    external_identity_id integer PRIMARY KEY
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    comicvine_id bigint NOT NULL UNIQUE,
    name text,
    start_year integer,
    publisher_comicvine_id bigint,
    publisher_name text,
    issue_count integer,
    image_url text,
    site_url text
);

CREATE TABLE public.comicvine_entities (
    kind public.comicvine_entity_kind NOT NULL,
    comicvine_id bigint NOT NULL,
    name text NOT NULL,
    site_url text,
    PRIMARY KEY (kind, comicvine_id)
);

CREATE TABLE public.comicvine_issue_entities (
    issue_external_identity_id integer NOT NULL
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    kind public.comicvine_entity_kind NOT NULL,
    comicvine_id bigint NOT NULL,
    -- One row per creator role, trimmed and lower case. Only people carry
    -- a role. Characters, teams, story arcs and locations keep it NULL.
    role text,
    CONSTRAINT comicvine_issue_entities_entity_fkey
        FOREIGN KEY (kind, comicvine_id)
        REFERENCES public.comicvine_entities (kind, comicvine_id),
    CONSTRAINT comicvine_issue_entities_role_normalized
        CHECK (role IS NULL OR (role <> '' AND role = lower(btrim(role)))),
    CONSTRAINT comicvine_issue_entities_role_person_only
        CHECK (role IS NULL OR kind = 'person')
);

-- A primary key column cannot hold NULL, so a unique index on the role with
-- NULL folded to '' stands in for the primary key.
CREATE UNIQUE INDEX ux_comicvine_issue_entities_identity_kind_id_role
    ON public.comicvine_issue_entities
    (issue_external_identity_id, kind, comicvine_id, COALESCE(role, ''));

-- "Issues by creator" (and by character, team, arc or location).
CREATE INDEX ix_comicvine_issue_entities_kind_id
    ON public.comicvine_issue_entities (kind, comicvine_id);
