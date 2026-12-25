-- #7915: list the providers an external identity can name.
-- Production, read only, 2026-12-24: all 89,000 rows use 'comicvine', and
-- every writer in roll-service writes 'comicvine'.
-- 'metron' is also allowed. Reader code counts a confirmed mapping from any
-- provider as mapped (#6346), and its tests use a Metron identity. No row
-- uses it yet. Metron publishing facts live in their own tables (#7806).
-- A new provider needs a new migration that widens this list.
-- Every allowed value is lower case, so readers compare the column directly.
ALTER TABLE public.external_identities
    ADD CONSTRAINT ck_external_identity_provider
    CHECK (provider IN ('comicvine', 'metron'));
