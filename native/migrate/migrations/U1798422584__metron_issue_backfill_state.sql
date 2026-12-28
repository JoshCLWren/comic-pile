-- #7807: track Metron issue-fact backfill per ComicVine issue identity.
--
-- Records whether a confirmed ComicVine issue identity has been matched to
-- Metron facts or confirmed missing in Metron, so batch backfill can stop and
-- resume without re-asking finished comics. Matched facts live in
-- metron_issue_facts; this table owns only the backfill cursor/state.
CREATE TABLE public.metron_issue_backfill_state (
    external_identity_id integer PRIMARY KEY
        REFERENCES public.external_identities (id) ON DELETE CASCADE,
    match_state text NOT NULL,
    metron_issue_key bigint,
    checked_at timestamp with time zone NOT NULL DEFAULT now(),
    updated_at timestamp with time zone NOT NULL DEFAULT now(),
    CONSTRAINT ck_metron_issue_backfill_match_state
        CHECK (match_state = ANY (ARRAY['matched'::text, 'none'::text])),
    CONSTRAINT ck_metron_issue_backfill_match_key
        CHECK ((match_state = 'matched') = (metron_issue_key IS NOT NULL)),
    CONSTRAINT ck_metron_issue_backfill_metron_key_positive
        CHECK (metron_issue_key IS NULL OR metron_issue_key > 0)
);

-- Backfill rotation: least recently checked / never-checked identities first.
CREATE INDEX ix_metron_issue_backfill_checked_at
    ON public.metron_issue_backfill_state USING btree (checked_at ASC, external_identity_id);

COMMENT ON COLUMN public.metron_issue_backfill_state.metron_issue_key IS 'external-id';
