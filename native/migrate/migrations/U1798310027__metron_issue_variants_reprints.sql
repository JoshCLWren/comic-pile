-- #7806: model Metron variant and reprint relationships as typed rows, not JSON.
-- Related Metron issue ids are remote provider identifiers (external-id), not
-- local foreign keys. The owning issue fact is a real FK so rows cannot outlive
-- the Metron fact they describe, and ON DELETE CASCADE keeps cleanup automatic.
-- Mark existing Metron/GCD remote keys as external-id for the schema guard.

COMMENT ON COLUMN public.metron_issue_facts.metron_issue_key IS 'external-id';
COMMENT ON COLUMN public.metron_issue_facts.gcd_issue_key IS 'external-id';
COMMENT ON COLUMN public.metron_series_facts.metron_series_key IS 'external-id';

CREATE TABLE public.metron_issue_variants (
    external_identity_id integer NOT NULL
        REFERENCES public.metron_issue_facts (external_identity_id) ON DELETE CASCADE,
    variant_metron_issue_id bigint NOT NULL CHECK (variant_metron_issue_id > 0),
    PRIMARY KEY (external_identity_id, variant_metron_issue_id)
);

COMMENT ON COLUMN public.metron_issue_variants.variant_metron_issue_id IS 'external-id';

CREATE TABLE public.metron_issue_reprints (
    external_identity_id integer NOT NULL
        REFERENCES public.metron_issue_facts (external_identity_id) ON DELETE CASCADE,
    reprint_metron_issue_id bigint NOT NULL CHECK (reprint_metron_issue_id > 0),
    PRIMARY KEY (external_identity_id, reprint_metron_issue_id)
);

COMMENT ON COLUMN public.metron_issue_reprints.reprint_metron_issue_id IS 'external-id';
