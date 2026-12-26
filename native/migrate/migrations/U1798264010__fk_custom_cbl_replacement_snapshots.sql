-- #7598: custom_cbl_replacement_snapshots carry real foreign keys. A
-- replacement snapshot is owned by its reader and names the target list and
-- the CBL source list it replaced; the snapshot is an owned row, so deleting
-- its owner list or source list cascades to the snapshot, the same way
-- global CBL migration snapshots cascade on their owner (#7833). Every FK
-- column gets a leading index (rule 3). Never erase or reinterpret existing
-- orphans: if any reference names no row, stop and report the count with no
-- rows changed, following the collection-exclusions slice (#7969).
LOCK TABLE public.custom_cbl_replacement_snapshots IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_lists bigint;
    missing_source_lists bigint;
    missing_users bigint;
BEGIN
    SELECT count(*) INTO missing_lists
    FROM public.custom_cbl_replacement_snapshots s
    WHERE NOT EXISTS (SELECT 1 FROM public.custom_cbl_lists l WHERE l.id = s.list_id);
    SELECT count(*) INTO missing_source_lists
    FROM public.custom_cbl_replacement_snapshots s
    WHERE NOT EXISTS (SELECT 1 FROM public.cbl_source_lists l WHERE l.id = s.source_list_id);
    SELECT count(*) INTO missing_users
    FROM public.custom_cbl_replacement_snapshots s
    WHERE NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = s.user_id);
    IF missing_lists <> 0 OR missing_source_lists <> 0 OR missing_users <> 0 THEN
        RAISE EXCEPTION 'custom_cbl_replacement_snapshots orphan references: % list_id, % source_list_id, % user_id; no rows changed',
            missing_lists, missing_source_lists, missing_users;
    END IF;
END
$$;

ALTER TABLE public.custom_cbl_replacement_snapshots
    ADD CONSTRAINT custom_cbl_replacement_snapshots_list_id_fkey
        FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE,
    ADD CONSTRAINT custom_cbl_replacement_snapshots_source_list_id_fkey
        FOREIGN KEY (source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE,
    ADD CONSTRAINT custom_cbl_replacement_snapshots_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

CREATE INDEX ix_custom_cbl_replacement_snapshots_list_id
    ON public.custom_cbl_replacement_snapshots(list_id);
CREATE INDEX ix_custom_cbl_replacement_snapshots_source_list_id
    ON public.custom_cbl_replacement_snapshots(source_list_id);
CREATE INDEX ix_custom_cbl_replacement_snapshots_user_id
    ON public.custom_cbl_replacement_snapshots(user_id);
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.list_id IS NULL;
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.source_list_id IS NULL;
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.user_id IS NULL;
