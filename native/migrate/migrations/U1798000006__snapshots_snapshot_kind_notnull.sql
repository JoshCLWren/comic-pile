-- #7914: only delta undo evidence is written today. U1797795459 purged
-- retired kinds; do not rewrite or delete any rows to satisfy constraints.
ALTER TABLE public.snapshots
    ADD CONSTRAINT snapshots_snapshot_kind_check CHECK (snapshot_kind IN ('delta')),
    ALTER COLUMN user_id SET NOT NULL;
