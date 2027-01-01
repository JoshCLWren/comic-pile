-- Convert snapshots.created_at to timestamptz for UTC semantics and DST-safe undo ordering
ALTER COLUMN snapshots.created_at TYPE timestamptz USING created_at AT TIME ZONE 'UTC';