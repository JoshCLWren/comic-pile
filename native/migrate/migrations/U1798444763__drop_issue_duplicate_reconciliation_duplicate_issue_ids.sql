-- #7598 step 2 of 2: retire issue_duplicate_reconciliations.duplicate_issue_ids
-- (integer[] with no per-element FK). U1798307135 created the join table
-- issue_duplicate_reconciliation_duplicate_issues with validated CASCADE FKs
-- and leading indexes, and backfilled every valid array element. No Rust,
-- frontend or SQL reader/writer remains on the array column. Dropping it
-- removes the last `legacy: #7598` marker on this family (ADR R10).
SET LOCAL lock_timeout = '5s';
LOCK TABLE public.issue_duplicate_reconciliations IN SHARE ROW EXCLUSIVE MODE;

DO $drop_duplicate_issue_ids_guard$
DECLARE
    missing_backfill bigint;
    first_missing bigint;
    null_elements bigint;
    orphan_elements bigint;
BEGIN
    -- Refuse the drop if any valid array element is not represented in the
    -- constrained join table, so no membership can be lost.
    SELECT count(*), min(r.id) INTO missing_backfill, first_missing
    FROM public.issue_duplicate_reconciliations r
    CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
    WHERE d.issue_id IS NOT NULL
      AND EXISTS (SELECT 1 FROM public.issues i WHERE i.id = d.issue_id)
      AND NOT EXISTS (
          SELECT 1 FROM public.issue_duplicate_reconciliation_duplicate_issues j
          WHERE j.reconciliation_id = r.id AND j.issue_id = d.issue_id
      );
    IF missing_backfill > 0 THEN
        RAISE EXCEPTION '#7598 drop refused: % valid duplicate_issue_ids elements are missing from the join table (first reconciliation id %)',
            missing_backfill, first_missing;
    END IF;

    -- Orphan and NULL array elements had no per-element FK and cannot be
    -- represented by the join table; report how many are discarded with the
    -- column instead of silently deleting or rewriting reconciliation rows.
    SELECT count(*) INTO null_elements
    FROM public.issue_duplicate_reconciliations r
    CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
    WHERE d.issue_id IS NULL;
    SELECT count(*) INTO orphan_elements
    FROM public.issue_duplicate_reconciliations r
    CROSS JOIN LATERAL unnest(r.duplicate_issue_ids) AS d(issue_id)
    WHERE d.issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = d.issue_id);

    RAISE NOTICE '#7598 drop duplicate_issue_ids: discarded % null and % orphan array elements; all valid elements remain in the join table',
        null_elements, orphan_elements;
END
$drop_duplicate_issue_ids_guard$;

ALTER TABLE public.issue_duplicate_reconciliations
    DROP COLUMN duplicate_issue_ids;
