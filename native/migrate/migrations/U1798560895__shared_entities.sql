-- Shared comic-fact entities and source identity mappings (#8265, part of #7575).
-- Design: docs/COMIC_FACTS_DESIGN.md.
-- Additive only: enums + two tables. No fill, no readers.

CREATE TYPE public.entity_kind AS ENUM (
    'person',
    'character',
    'team',
    'story_arc',
    'location'
);

CREATE TYPE public.metadata_source_kind AS ENUM (
    'comicvine',
    'gcd',
    'metron',
    'file_scan',
    'admin'
);

CREATE TABLE public.entities (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind public.entity_kind NOT NULL,
    display_name text NOT NULL,
    normalized_name text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT entities_display_name_not_blank
        CHECK (btrim(display_name) <> ''),
    CONSTRAINT entities_normalized_name_normalized
        CHECK (normalized_name <> '' AND normalized_name = lower(btrim(normalized_name)))
);

CREATE INDEX ix_entities_kind_normalized_name
    ON public.entities (kind, normalized_name);

CREATE TABLE public.entity_source_ids (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    entity_id bigint NOT NULL
        REFERENCES public.entities (id) ON DELETE CASCADE,
    source_kind public.metadata_source_kind NOT NULL,
    comicvine_entity_kind public.comicvine_entity_kind,
    comicvine_entity_id bigint,
    gcd_entity_kind public.comicvine_entity_kind,
    gcd_entity_id bigint,
    metron_entity_kind public.comicvine_entity_kind,
    metron_entity_id bigint,
    external_ref text,
    source_record_id text,
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    created_by_user_id integer
        REFERENCES public.users (id) ON DELETE SET NULL,
    CONSTRAINT entity_source_ids_source_kind_known
        CHECK (source_kind IN ('comicvine', 'gcd', 'metron', 'file_scan')),
    CONSTRAINT entity_source_ids_payload_arc
        CHECK (
            (source_kind = 'comicvine'
                AND comicvine_entity_kind IS NOT NULL
                AND comicvine_entity_id IS NOT NULL
                AND metron_entity_kind IS NULL AND metron_entity_id IS NULL
                AND gcd_entity_kind IS NULL AND gcd_entity_id IS NULL
                AND external_ref IS NULL)
            OR (source_kind = 'metron'
                AND metron_entity_kind IS NOT NULL
                AND metron_entity_id IS NOT NULL
                AND comicvine_entity_kind IS NULL AND comicvine_entity_id IS NULL
                AND gcd_entity_kind IS NULL AND gcd_entity_id IS NULL
                AND external_ref IS NULL)
            OR (source_kind = 'file_scan'
                AND external_ref IS NOT NULL
                AND comicvine_entity_kind IS NULL AND comicvine_entity_id IS NULL
                AND metron_entity_kind IS NULL AND metron_entity_id IS NULL
                AND gcd_entity_kind IS NULL AND gcd_entity_id IS NULL)
            OR (source_kind = 'gcd'
                AND comicvine_entity_kind IS NULL AND comicvine_entity_id IS NULL
                AND metron_entity_kind IS NULL AND metron_entity_id IS NULL
                AND (
                    (gcd_entity_kind IS NOT NULL AND gcd_entity_id IS NOT NULL
                        AND external_ref IS NULL)
                    OR (gcd_entity_kind IS NULL AND gcd_entity_id IS NULL
                        AND external_ref IS NOT NULL)
                ))
        ),
    CONSTRAINT entity_source_ids_comicvine_entity_fkey
        FOREIGN KEY (comicvine_entity_kind, comicvine_entity_id)
        REFERENCES public.comicvine_entities (kind, comicvine_id)
        ON DELETE RESTRICT
);

CREATE INDEX ix_entity_source_ids_entity_id
    ON public.entity_source_ids (entity_id);

CREATE INDEX ix_entity_source_ids_created_by_user_id
    ON public.entity_source_ids (created_by_user_id);

CREATE INDEX ix_entity_source_ids_comicvine_entity
    ON public.entity_source_ids (comicvine_entity_kind, comicvine_entity_id);

CREATE UNIQUE INDEX ux_entity_source_ids_comicvine_identity
    ON public.entity_source_ids (source_kind, comicvine_entity_kind, comicvine_entity_id)
    WHERE source_kind = 'comicvine';

CREATE UNIQUE INDEX ux_entity_source_ids_metron_identity
    ON public.entity_source_ids (source_kind, metron_entity_kind, metron_entity_id)
    WHERE source_kind = 'metron';

CREATE UNIQUE INDEX ux_entity_source_ids_gcd_pair_identity
    ON public.entity_source_ids (source_kind, gcd_entity_kind, gcd_entity_id)
    WHERE source_kind = 'gcd' AND gcd_entity_id IS NOT NULL;

CREATE UNIQUE INDEX ux_entity_source_ids_external_ref_identity
    ON public.entity_source_ids (source_kind, external_ref)
    WHERE external_ref IS NOT NULL;

COMMENT ON COLUMN public.entity_source_ids.gcd_entity_id IS 'external-id';
COMMENT ON COLUMN public.entity_source_ids.metron_entity_id IS 'external-id';
