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
-- Guard the conversion on the current column type. Fresh databases built
-- from V1__baseline already create `snapshots.created_at` as timestamptz;
-- running the `USING created_at AT TIME ZONE 'UTC'` expression against an
-- already-timestamptz column would reinterpret each stored instant in the
-- session TimeZone and corrupt timestamps and undo ordering. Databases whose
-- column is still `timestamp without time zone` convert it once with UTC
-- semantics; fresh timestamptz databases skip the ALTER as a no-op.

DO $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM information_schema.columns
        WHERE table_schema = 'public'
          AND table_name = 'snapshots'
          AND column_name = 'created_at'
          AND data_type = 'timestamp without time zone'
    ) THEN
        ALTER TABLE public.snapshots
            ALTER COLUMN created_at TYPE timestamptz
                USING created_at AT TIME ZONE 'UTC';
    END IF;
END
$$;
