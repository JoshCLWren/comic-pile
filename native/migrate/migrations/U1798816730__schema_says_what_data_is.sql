-- #7603: Complete the remaining snapshots.created_at timestamptz conversion.
--
-- Production read-only information_schema (2026-12-29) confirms
-- snapshots.created_at is still `timestamp without time zone`, the only
-- timestamp-without-zone column in the schema. Undo compares it to NOW()
-- (timestamptz), so the comparison is type-unstable and depends on the
-- server timezone setting.
--
-- Writers store UTC (issue_service.rs, undo_snapshot.rs, issue_mutation.rs
-- all use NOW() for created_at; the server TimeZone is UTC). Converting to
-- timestamptz with `AT TIME ZONE 'UTC'` interprets existing wall-clock
-- values as UTC instants and makes `ORDER BY created_at DESC` DST-safe
-- across the spring-forward / fall-back boundary.
--
-- This is a one-way type confirmation: a USING clause would corrupt data if
-- applied to an already-timestamptz column, so it is only applied here where
-- production information_schema confirms the source type is still
-- `timestamp without time zone`. Fresh databases built from V1__baseline
-- already have timestamptz; this migration is a no-op for them once the
-- column type matches.

ALTER TABLE public.snapshots
    ALTER COLUMN created_at TYPE timestamptz
        USING created_at AT TIME ZONE 'UTC';
