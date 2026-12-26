-- #7598: reading_abandonment_operations.anchor_issue_id and list_id are real
-- foreign keys. An operation is owned by its list, so deleting the list
-- cascades to the operation; the branch anchor names an issue, so deleting it
-- cascades to the operation too. These are owned rows, not archived history,
-- so they cascade rather than survive their subject. Never erase or
-- reinterpret existing orphans: if any reference names no row, stop and
-- report the count with no rows changed, following the collection-exclusions
-- slice (#7969).
LOCK TABLE public.reading_abandonment_operations IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_issues bigint;
    missing_lists bigint;
BEGIN
    SELECT count(*) INTO missing_issues
    FROM public.reading_abandonment_operations o
    WHERE o.anchor_issue_id IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM public.issues i WHERE i.id = o.anchor_issue_id);
    SELECT count(*) INTO missing_lists
    FROM public.reading_abandonment_operations o
    WHERE NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists l WHERE l.id = o.list_id);
    IF missing_issues <> 0 OR missing_lists <> 0 THEN
        RAISE EXCEPTION 'reading_abandonment_operations orphan references: % anchor_issue_id, % list_id; no rows changed',
            missing_issues, missing_lists;
    END IF;
END
$$;

ALTER TABLE public.reading_abandonment_operations
    ADD CONSTRAINT reading_abandonment_operations_anchor_issue_id_fkey
        FOREIGN KEY (anchor_issue_id) REFERENCES public.issues(id) ON DELETE CASCADE,
    ADD CONSTRAINT reading_abandonment_operations_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

CREATE INDEX ix_reading_abandonment_operations_anchor_issue_id
    ON public.reading_abandonment_operations(anchor_issue_id);
CREATE INDEX ix_reading_abandonment_operations_list_id
    ON public.reading_abandonment_operations(list_id);
COMMENT ON COLUMN public.reading_abandonment_operations.anchor_issue_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_operations.list_id IS NULL;
