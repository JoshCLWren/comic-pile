-- #7806: store Metron publishing facts beside, never in, ComicVine facts.
-- The importer must match the canonical ComicVine id and resolve its durable
-- external identity before writing one of these rows. Do not match by title.
-- Reference the archive identity, not the typed ComicVine row: normalizing
-- ComicVine deletes and recreates that row, and must not erase Metron facts.
-- Metron and GCD keys are remote identifiers, not local foreign keys.
CREATE TABLE public.metron_issue_facts (
    external_identity_id integer PRIMARY KEY
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    metron_issue_key bigint NOT NULL UNIQUE CHECK (metron_issue_key > 0),
    price numeric CHECK (price >= 0 AND price < 'Infinity'::numeric),
    page_count integer CHECK (page_count >= 0),
    upc text,
    sku text,
    order_cutoff_date date,
    store_date date,
    gcd_issue_key text,
    refreshed_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE public.metron_series_facts (
    external_identity_id integer PRIMARY KEY
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    metron_series_key bigint NOT NULL UNIQUE CHECK (metron_series_key > 0),
    series_type text,
    refreshed_at timestamptz NOT NULL DEFAULT now()
);
