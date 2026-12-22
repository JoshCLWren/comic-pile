-- #7598, global CBL migration snapshots only. V13 captured the original
-- personal list and its owner in the snapshot. The typed snapshot fields
-- preserve those values independently of the live list.
LOCK TABLE public.global_cbl_migration_snapshots IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    repaired bigint;
    unresolved bigint;
BEGIN
    -- An invalid owner is recoverable only when BOTH the historical identity
    -- and the still-linked list identify the same live reader. Do not move
    -- snapshots between accounts, null history, or guess from list names.
    UPDATE public.global_cbl_migration_snapshots s
    SET user_id = l.user_id
    FROM public.global_cbl_migration_snapshot_fields f
    JOIN public.custom_cbl_lists l
      ON l.id = f.custom_cbl_list_id AND l.user_id = f.user_id
    JOIN public.users u ON u.id = l.user_id
    WHERE s.id = f.snapshot_id AND s.custom_cbl_list_id = l.id
      AND NOT EXISTS (SELECT 1 FROM public.users original WHERE original.id = s.user_id);
    GET DIAGNOSTICS repaired = ROW_COUNT;

    SELECT count(*) INTO unresolved
    FROM public.global_cbl_migration_snapshots s
    WHERE NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = s.user_id);
    IF unresolved <> 0 THEN
        RAISE EXCEPTION '#7598: % global CBL snapshot owner(s) cannot be recovered from matching historical and live list owners; refusing to discard or reassign history', unresolved;
    END IF;
    RAISE NOTICE '#7598: % global CBL snapshot orphan owner(s) restored; zero snapshots deleted', repaired;
END;
$$;

CREATE INDEX ix_global_cbl_migration_snapshots_user_id
    ON public.global_cbl_migration_snapshots (user_id);

-- These are reader-owned migration snapshots, not the shared definition.
-- Their existing personal-list FK already cascades on list deletion.
ALTER TABLE public.global_cbl_migration_snapshots
    ADD CONSTRAINT global_cbl_migration_snapshots_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES public.users (id) ON DELETE CASCADE;

COMMENT ON COLUMN public.global_cbl_migration_snapshots.user_id IS NULL;
