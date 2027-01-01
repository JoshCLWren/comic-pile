-- Confirm snapshots.created_at is timestamptz for UTC semantics and DST-safe undo ordering.
-- The column was already `timestamp with time zone` in V1__baseline; no intermediate
-- migration changed its type, so this is a type confirmation only (no USING clause:
-- applying `created_at AT TIME ZONE 'UTC'` to an already-timestamptz value would shift
-- data by the server timezone offset and corrupt existing rows).
ALTER COLUMN snapshots.created_at TYPE timestamptz;
