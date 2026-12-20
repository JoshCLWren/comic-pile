-- #7601 (Part of #7590): drop two leftover tables that no code reads or writes.
--
--   * public.bench_cache_kv - the old KV cache table. The cache itself was
--     removed in #2969, leaving only the table behind.
--   * public.locg_rating_import_20261002 - one-off League of Comic Geeks
--     rating import staging from 2026-10-02.
--
-- Neither table holds a user data class: one was a disposable cache and the
-- other a one-off import scratch area. The drop is irreversible, but both are
-- disposable by design and can be recreated from their historical definitions
-- if they are ever needed again. No migration in this repository creates
-- them, so nothing else in the schema history depends on them.
--
-- Deliberately no CASCADE: if a kept table still has a foreign key to either
-- table, or a view depends on one, this migration fails instead of silently
-- dropping the dependency. Nothing in the repository declares such a
-- dependency.

DROP TABLE IF EXISTS public.bench_cache_kv;
DROP TABLE IF EXISTS public.locg_rating_import_20261002;
