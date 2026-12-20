-- #7404: publication status and the next solicited issue for a tracked series.
--
-- ComicVine has no series status, end year or solicitation signal: it adds an
-- issue on its release day, so a seven-week gap looks the same as a dead
-- series. Metron exposes status (Ongoing/Hiatus/Cancelled/Complete), year_end
-- and solicited issues with store_date/foc_date. This table is the durable
-- projection of that provider state for one (thread, confirmed ComicVine
-- series identity) pair.
--
-- A Metron miss is a real row with match_state = 'none' and a checked_at, so
-- the same volume is not re-queried on every run. When Metron is unavailable
-- or unconfigured, match_state = 'unavailable' and the ComicVine release-gap
-- fallback stays the only status claim. Solicitation columns stay NULL unless
-- Metron actually answered: no next issue is ever fabricated.
CREATE TABLE public.series_publication_status (
    id bigserial PRIMARY KEY,
    thread_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    provider text NOT NULL DEFAULT 'metron',
    match_state text NOT NULL,
    metron_series_id bigint,
    provider_status text,
    year_end integer,
    issue_count integer,
    series_type text,
    provider_modified_at text,
    next_issue_number text,
    next_store_date date,
    next_foc_date date,
    fallback_activity text NOT NULL DEFAULT 'unknown',
    fallback_source text NOT NULL DEFAULT 'comicvine_release_gap',
    fallback_newest_store_date date,
    fallback_gap_days integer,
    checked_at timestamp with time zone,
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT ck_series_publication_match_state
        CHECK (match_state = ANY (ARRAY['matched'::text, 'none'::text, 'unavailable'::text])),
    CONSTRAINT ck_series_publication_fallback_activity
        CHECK (fallback_activity = ANY (ARRAY['active'::text, 'inactive'::text, 'unknown'::text])),
    CONSTRAINT ck_series_publication_metron_id
        CHECK ((match_state = 'matched') = (metron_series_id IS NOT NULL))
);

CREATE UNIQUE INDEX ux_series_publication_thread_identity
    ON public.series_publication_status USING btree (thread_id, external_identity_id);

-- Refresh rotation: least recently checked rows first.
CREATE INDEX ix_series_publication_checked_at
    ON public.series_publication_status USING btree (checked_at ASC NULLS FIRST, id);

ALTER TABLE ONLY public.series_publication_status
    ADD CONSTRAINT series_publication_status_thread_id_fkey
    FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.series_publication_status
    ADD CONSTRAINT series_publication_status_external_identity_id_fkey
    FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;
