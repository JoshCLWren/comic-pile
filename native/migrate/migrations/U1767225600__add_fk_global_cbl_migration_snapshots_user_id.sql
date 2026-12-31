BEGIN;

-- Ensure no orphan rows exist before adding the foreign key
DO $$
DECLARE
    orphan_count int;
BEGIN
    SELECT COUNT(*) INTO orphan_count
    FROM global_cbl_migration_snapshots g
    LEFT JOIN users u ON u.id = g.user_id
    WHERE g.user_id IS NOT NULL AND u.id IS NULL;

    IF orphan_count > 0 THEN
        RAISE EXCEPTION 'Orphan rows detected in global_cbl_migration_snapshots (user_id=% rows)', orphan_count;
    END IF;
END $$;

-- Add the foreign key constraint
ALTER TABLE global_cbl_migration_snapshots
ADD CONSTRAINT fk_global_cbl_migration_snapshots_user_id
FOREIGN KEY (user_id) REFERENCES users(id)
ON DELETE CASCADE;

COMMIT;