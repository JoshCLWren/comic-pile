-- #7598: issue_duplicate_reconciliations.duplicate_issue_ids is an id list
-- (integer[]) with no per-element FK. Expand-first: create a join table with
-- real FKs so duplicate issue membership is relational and constrained. The
-- original array column remains for the expand window (R10); a later drop
-- migration removes it once no reader needs it.
--
-- The reconciliation row is owned history; deleting the reconciliation or the
-- issue cascades the link. Never erase or reinterpret existing rows.
LOCK TABLE public.issue_duplicate_reconciliations IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE IF NOT EXISTS public.issue_duplicate_reconciliation_duplicate_issues (
    reconciliation_id bigint NOT NULL,
    issue_id integer NOT NULL,
    CONSTRAINT issue_duplicate_reconciliation_duplicate_issues_pkey
        PRIMARY KEY (reconciliation_id, issue_id),
    CONSTRAINT issue_duplicate_reconciliation_duplicate_issues_reconciliation_fkey
        FOREIGN KEY (reconciliation_id)
        REFERENCES public.issue_duplicate_reconciliations(id)
        ON DELETE CASCADE,
    CONSTRAINT issue_duplicate_reconciliation_duplicate_issues_issue_fkey
        FOREIGN KEY (issue_id) REFERENCES public.issues(id)
        ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS ix_issue_duplicate_reconciliation_duplicate_issues_issue_id
    ON public.issue_duplicate_reconciliation_duplicate_issues USING btree (issue_id);

DO $$
DECLARE
    null_elements bigint;
    missing_issues bigint;
BEGIN
    -- Orphan array elements (NULL or referencing a missing issue) are expected:
    -- the array had no per-element FK and issue deletion paths existed. Skip
    -- them when backfilling the join table and report the counts instead of
    -- aborting the deployment.
    SELECT count(*) INTO null_elements
    FROM public.issue_duplicate_reconciliations r
    CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
    WHERE d.issue_id IS NULL;

    SELECT count(*) INTO missing_issues
    FROM (
        SELECT DISTINCT d.issue_id
        FROM public.issue_duplicate_reconciliations r
        CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
    ) d
    WHERE NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = d.issue_id);

    RAISE NOTICE 'issue_duplicate_reconciliation_duplicate_issues: skipped % null elements and % orphan issue_id elements when backfilling the join table',
        null_elements, missing_issues;
END
$$;

INSERT INTO public.issue_duplicate_reconciliation_duplicate_issues (reconciliation_id, issue_id)
SELECT r.id, d.issue_id
FROM public.issue_duplicate_reconciliations r
CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
WHERE d.issue_id IS NOT NULL
  AND EXISTS (SELECT 1 FROM public.issues i WHERE i.id = d.issue_id)
ON CONFLICT DO NOTHING;

-- Remove the legacy marker: the array column's elements are now backed by FKs
-- via the join table; a later drop migration removes the array column.
COMMENT ON COLUMN public.issue_duplicate_reconciliations.duplicate_issue_ids IS NULL;
