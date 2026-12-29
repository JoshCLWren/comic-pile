-- Shared comic-fact rows and source assertions (#8266, part of #7575).
-- Design: docs/COMIC_FACTS_DESIGN.md.
-- Depends on U1798560895__shared_entities.sql. Additive only: enum + two tables.
-- No fill, no readers.

CREATE TYPE public.fact_kind AS ENUM (
    'credit',
    'character',
    'team',
    'story_arc',
    'location'
);

CREATE TABLE public.facts (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    subject_catalog_issue_id bigint
        REFERENCES public.catalog_issues (id) ON DELETE CASCADE,
    subject_catalog_series_id bigint
        REFERENCES public.catalog_series (id) ON DELETE CASCADE,
    entity_id bigint NOT NULL
        REFERENCES public.entities (id) ON DELETE RESTRICT,
    role text,
    fact_kind public.fact_kind NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT facts_subject_arc
        CHECK (num_nonnulls(subject_catalog_issue_id, subject_catalog_series_id) = 1),
    CONSTRAINT facts_role_shape
        CHECK (
            (fact_kind = 'credit' AND role IS NOT NULL AND role <> '' AND role = lower(btrim(role)))
            OR (fact_kind IN ('character', 'team', 'story_arc', 'location') AND role IS NULL)
        )
);

CREATE INDEX ix_facts_entity_id
    ON public.facts (entity_id);

CREATE UNIQUE INDEX ux_facts_issue_identity
    ON public.facts (subject_catalog_issue_id, entity_id, fact_kind, COALESCE(role, ''))
    WHERE subject_catalog_issue_id IS NOT NULL;

CREATE UNIQUE INDEX ux_facts_series_identity
    ON public.facts (subject_catalog_series_id, entity_id, fact_kind, COALESCE(role, ''))
    WHERE subject_catalog_series_id IS NOT NULL;

CREATE TABLE public.fact_sources (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    fact_id bigint NOT NULL
        REFERENCES public.facts (id) ON DELETE CASCADE,
    source_kind public.metadata_source_kind NOT NULL,
    comicvine_issue_external_identity_id integer
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    comicvine_series_external_identity_id integer
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    gcd_source_ref text,
    metron_source_row_id bigint,
    file_scan_ref text,
    admin_user_id integer
        REFERENCES public.users (id) ON DELETE SET NULL,
    source_record_ref text,
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    is_correction boolean NOT NULL DEFAULT false,
    target_source_kind public.metadata_source_kind,
    target_record_ref text,
    note text,
    CONSTRAINT fact_sources_origin_arc
        CHECK (
            (source_kind = 'admin'
                AND comicvine_issue_external_identity_id IS NULL
                AND comicvine_series_external_identity_id IS NULL
                AND gcd_source_ref IS NULL
                AND metron_source_row_id IS NULL
                AND file_scan_ref IS NULL)
            OR (source_kind = 'comicvine'
                AND num_nonnulls(comicvine_issue_external_identity_id, comicvine_series_external_identity_id) = 1
                AND gcd_source_ref IS NULL
                AND metron_source_row_id IS NULL
                AND file_scan_ref IS NULL)
            OR (source_kind = 'metron'
                AND metron_source_row_id IS NOT NULL
                AND comicvine_issue_external_identity_id IS NULL
                AND comicvine_series_external_identity_id IS NULL
                AND gcd_source_ref IS NULL
                AND file_scan_ref IS NULL)
            OR (source_kind = 'gcd'
                AND gcd_source_ref IS NOT NULL
                AND comicvine_issue_external_identity_id IS NULL
                AND comicvine_series_external_identity_id IS NULL
                AND metron_source_row_id IS NULL
                AND file_scan_ref IS NULL)
            OR (source_kind = 'file_scan'
                AND file_scan_ref IS NOT NULL
                AND comicvine_issue_external_identity_id IS NULL
                AND comicvine_series_external_identity_id IS NULL
                AND gcd_source_ref IS NULL
                AND metron_source_row_id IS NULL)
        ),
    CONSTRAINT fact_sources_record_ref_required
        CHECK (source_kind = 'admin' OR source_record_ref IS NOT NULL),
    CONSTRAINT fact_sources_correction_target_shape
        CHECK (
            (NOT is_correction AND target_source_kind IS NULL AND target_record_ref IS NULL)
            OR (is_correction AND source_kind = 'admin'
                AND (
                    (target_source_kind IS NULL AND target_record_ref IS NULL)
                    OR (target_source_kind IS NOT NULL AND target_record_ref IS NOT NULL)
                ))
        )
);

CREATE INDEX ix_fact_sources_fact_id
    ON public.fact_sources (fact_id);

CREATE INDEX ix_fact_sources_comicvine_issue_external_identity_id
    ON public.fact_sources (comicvine_issue_external_identity_id);

CREATE INDEX ix_fact_sources_comicvine_series_external_identity_id
    ON public.fact_sources (comicvine_series_external_identity_id);

CREATE INDEX ix_fact_sources_gcd_source_ref
    ON public.fact_sources (gcd_source_ref);

CREATE INDEX ix_fact_sources_metron_source_row_id
    ON public.fact_sources (metron_source_row_id);

CREATE INDEX ix_fact_sources_file_scan_ref
    ON public.fact_sources (file_scan_ref);

CREATE INDEX ix_fact_sources_admin_user_id
    ON public.fact_sources (admin_user_id);

CREATE UNIQUE INDEX ux_fact_sources_comicvine_issue_origin
    ON public.fact_sources (fact_id, source_kind, comicvine_issue_external_identity_id)
    WHERE comicvine_issue_external_identity_id IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_comicvine_series_origin
    ON public.fact_sources (fact_id, source_kind, comicvine_series_external_identity_id)
    WHERE comicvine_series_external_identity_id IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_gcd_origin
    ON public.fact_sources (fact_id, source_kind, gcd_source_ref)
    WHERE gcd_source_ref IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_metron_origin
    ON public.fact_sources (fact_id, source_kind, metron_source_row_id)
    WHERE metron_source_row_id IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_file_scan_origin
    ON public.fact_sources (fact_id, source_kind, file_scan_ref)
    WHERE file_scan_ref IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_admin_plain_assertion
    ON public.fact_sources (fact_id)
    WHERE source_kind = 'admin' AND NOT is_correction;

CREATE UNIQUE INDEX ux_fact_sources_correction_target
    ON public.fact_sources (fact_id, target_source_kind, target_record_ref)
    WHERE is_correction AND target_source_kind IS NOT NULL AND target_record_ref IS NOT NULL;

CREATE UNIQUE INDEX ux_fact_sources_correction_whole_fact
    ON public.fact_sources (fact_id)
    WHERE is_correction AND target_source_kind IS NULL AND target_record_ref IS NULL;

COMMENT ON COLUMN public.fact_sources.metron_source_row_id IS 'legacy: #7575';
