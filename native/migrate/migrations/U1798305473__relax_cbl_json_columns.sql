-- #7661: let writers stop filling the retired CBL JSON columns.
--
-- This is the code-only step before the contract drop. The columns stay for
-- rollback and for the follow-up value-comparing drop migration, but new code
-- omits them, so they must accept NULL. Deploy runs this migration before the
-- new code; old code that still writes these columns keeps working.
ALTER TABLE public.catalog_commit_receipts
    ALTER COLUMN response_json DROP NOT NULL;

ALTER TABLE public.custom_cbl_replacement_snapshots
    ALTER COLUMN before_state_json DROP NOT NULL,
    ALTER COLUMN after_state_json DROP NOT NULL;

ALTER TABLE public.global_cbl_migration_snapshots
    ALTER COLUMN snapshot_json DROP NOT NULL;

ALTER TABLE public.global_cbl_personal_state_snapshots
    ALTER COLUMN definition_identity_sequence DROP NOT NULL,
    ALTER COLUMN definition_identity_sequence DROP DEFAULT,
    ALTER COLUMN personal_state_json DROP NOT NULL,
    ALTER COLUMN personal_state_json DROP DEFAULT;
