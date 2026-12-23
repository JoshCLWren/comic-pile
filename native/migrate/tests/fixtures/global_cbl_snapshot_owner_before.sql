-- Reset only this family's constraint and index on a freshly migrated
-- disposable DB to exercise the exact pre-upgrade state.
ALTER TABLE public.global_cbl_migration_snapshots
    DROP CONSTRAINT global_cbl_migration_snapshots_user_id_fkey;
DROP INDEX public.ix_global_cbl_migration_snapshots_user_id;
COMMENT ON COLUMN public.global_cbl_migration_snapshots.user_id IS 'legacy: #7590';

INSERT INTO public.users (id, username) VALUES
    (7598001, 'snapshot-owner-a'), (7598002, 'snapshot-owner-b');
INSERT INTO public.custom_cbl_lists (id, user_id, name, created_at, updated_at)
VALUES (7598011, 7598001, 'Good', now(), now()),
       (7598012, 7598001, 'Recoverable', now(), now()),
       (7598013, 7598002, 'Ambiguous', now(), now());

-- Rows 12 and 13 have an absent owner in the legacy column. In row 13
-- the captured reader and the live list owner disagree.
INSERT INTO public.global_cbl_migration_snapshots
    (id, custom_cbl_list_id, user_id, definition_key, snapshot_json)
SELECT id, id, owner, 'snapshot-owner-fixture', jsonb_build_object(
    'custom_cbl_list_id', id, 'user_id', 7598001, 'name', 'Unchanged',
    'description', NULL, 'mode', 'strict', 'source_cbl_source_list_id', NULL,
    'source_revision_sha', NULL, 'source_content_hash', NULL, 'entries', '[]'::jsonb)
FROM (VALUES (7598011, 7598001), (7598012, -7598999), (7598013, -7598999)) v(id, owner);
