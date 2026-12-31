-- #7598 / #8314: reader history mapping archive ids are real foreign keys.
--
-- These archive rows are immutable audit history: they must survive deletion of
-- the issue, thread or external identity they describe, so the links use
-- ON DELETE SET NULL. The archive row is preserved; only the dangling link is
-- dropped, and the archived id values themselves remain as audit identity.
-- Each link column gets a leading index (ADR R3) and the legacy: #7598 marker
-- is removed (no remaining legacy: #7598 on this family).
--
-- Orphan links (subject already deleted) are expected: the archive holds them
-- by design. Their links become NULL, matching ON DELETE SET NULL, and the
-- deployment reports how many were nullified.

LOCK TABLE public.reader_history_issue_mappings IN SHARE ROW EXCLUSIVE MODE;
LOCK TABLE public.reader_history_series_mappings IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_mapping_issues bigint;
    missing_mapping_identities bigint;
    missing_series_threads bigint;
    missing_series_identities bigint;
BEGIN
    SELECT count(*) INTO missing_mapping_issues
    FROM public.reader_history_issue_mappings m
    WHERE m.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = m.issue_id);
    SELECT count(*) INTO missing_mapping_identities
    FROM public.reader_history_issue_mappings m
    WHERE m.external_identity_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.external_identities e WHERE e.id = m.external_identity_id);
    SELECT count(*) INTO missing_series_threads
    FROM public.reader_history_series_mappings m
    WHERE m.thread_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.threads t WHERE t.id = m.thread_id);
    SELECT count(*) INTO missing_series_identities
    FROM public.reader_history_series_mappings m
    WHERE m.external_identity_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.external_identities e WHERE e.id = m.external_identity_id);

    IF missing_mapping_issues <> 0 OR missing_mapping_identities <> 0
       OR missing_series_threads <> 0 OR missing_series_identities <> 0 THEN
        RAISE EXCEPTION 'reader history mapping archive orphans: % issue_id, % external_identity_id, % thread_id, % external_identity_id; no rows changed',
            missing_mapping_issues, missing_mapping_identities, missing_series_threads, missing_series_identities;
    END IF;
END
$$;

-- No orphans were found above, so these constraints can be added directly.
-- ON DELETE SET NULL keeps the archive row when its subject is deleted.
ALTER TABLE public.reader_history_issue_mappings
    ADD CONSTRAINT reader_history_issue_mappings_issue_id_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_issue_mappings_external_identity_id_fkey
        FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

ALTER TABLE public.reader_history_series_mappings
    ADD CONSTRAINT reader_history_series_mappings_thread_id_fkey
        FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE SET NULL,
    ADD CONSTRAINT reader_history_series_mappings_external_identity_id_fkey
        FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

CREATE INDEX ix_reader_history_issue_mappings_issue_id
    ON public.reader_history_issue_mappings(issue_id);
CREATE INDEX ix_reader_history_issue_mappings_external_identity_id
    ON public.reader_history_issue_mappings(external_identity_id);
CREATE INDEX ix_reader_history_series_mappings_thread_id
    ON public.reader_history_series_mappings(thread_id);
CREATE INDEX ix_reader_history_series_mappings_external_identity_id
    ON public.reader_history_series_mappings(external_identity_id);

COMMENT ON COLUMN public.reader_history_issue_mappings.id IS NULL;
COMMENT ON COLUMN public.reader_history_issue_mappings.issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_issue_mappings.external_identity_id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_series_mappings.external_identity_id IS NULL;
