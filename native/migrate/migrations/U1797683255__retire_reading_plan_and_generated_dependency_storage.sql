-- #3679: remove obsolete Reading Plan, ContinuityRule, compiled-edge and
-- legacy-placement storage, after the runtime references were retired by
-- #3677/#3678/#6509.
--
-- Bounded pre-change inventory (read-only; no legacy data is copied into a new
-- archive table):
--   * continuity_plans / reading_plan_issues / reading_plan_sources /
--     reading_plan_source_placements / reading_plan_dependencies are retired
--     product storage. Canonical reader intent lives in custom_cbl_lists and
--     custom_cbl_entries: stable list/issue ids, authored order, modes,
--     gates, holds and skips, overlap decisions and source links are kept
--     untouched. Distinct same-name lists (for example QA's two "Absolute
--     Universe" definitions, 76 and 105 entries) stay distinct by id; no
--     name/count matching is performed. Two empty Plans simply disappear.
--     Tags already moved from uniquely bridged Plans to Reading Lists in
--     U1797322897; unbridged Plans have no canonical stable id, so their
--     legacy ContinuityPlan tag assignments are removed rather than guessed.
--   * continuity_rules / continuity_rule_selected_members are the retired
--     generalized execution rules. Explicit prerequisites remain in
--     dependencies.
--   * QA migration cases: lists that share a name (for example QA's two
--     "Absolute Universe" lists with 76/105 entries, or the two 129-entry
--     "America's Best Comics" lists) are preserved as distinct ids with their
--     own authored order, modes, holds and skips; no name/count matching is
--     used. Empty Plans disappear without creating lists. Stale legacy
--     reading_plan_sources.raw_source_path labels disappear with that table
--     without rewriting canonical list names or source links. Ambiguous
--     bridge associations (one canonical list reached by several legacy
--     Plans) keep their canonical list row; no tag, subscription, receipt or
--     edge is guessed from the ambiguous bridge, and only associations
--     already stored by stable canonical list id remain.
--   * Generated dependency rows (origin='converted', or null-origin
--     compiled/legacy notes cbl-order:%, canonical:rule:% and
--     canonical:rule-backfill:%) are obsolete artifacts and are deleted.
--     Reader-authored prerequisites (origin='reader') and unknown-historical
--     prerequisites (origin NULL with null or semantic note) are preserved, so
--     no generated edge is promoted.
--   * reading_plan_release_sources keeps canonical Reading List-owned
--     subscriptions (same id, list, thread, volume, enabled, timestamps and
--     last_synced_at). Rows with custom_cbl_list_id IS NULL carry only
--     unresolved legacy Plan provenance and cannot execute; they are removed
--     instead of being guessed or kept as an archive. The legacy plan_id
--     column, index and FK are then dropped.
--   * cbl_adoption_receipts keeps every durable receipt row and its stored
--     response; only the retired plan_id column, index and FK are dropped.
--   * tag_assignments keeps tag definitions and canonical
--     ReadingList/Thread/Issue assignments; ContinuityPlan target rows are
--     removed with the Plan storage they name.
--   * Reading List tags, collection exclusions, release subscriptions,
--     ratings/read events, issue order/progress and source provenance are not
--     rewritten.
--
-- The migration is forward-only and runs inside the migration transaction, so
-- a failure recovers by leaving every table and row unchanged.

-- 1. Generated/compiled dependency rows only; explicit prerequisites stay.
DELETE FROM public.dependencies
WHERE origin = 'converted'
   OR (origin IS NULL
       AND (note LIKE 'cbl-order:%'
            OR note LIKE 'canonical:rule:%'
            OR note LIKE 'canonical:rule-backfill:%'));

-- 2. Historical ContinuityPlan tag targets disappear with their Plan storage.
DELETE FROM public.tag_assignments
WHERE target_type = 'ContinuityPlan';

-- 3. Canonical release subscriptions stay; detached legacy-only rows and the
--    legacy Plan column are removed.
DELETE FROM public.reading_plan_release_sources
WHERE custom_cbl_list_id IS NULL;

DROP INDEX IF EXISTS public.ix_release_sources_plan_id;

ALTER TABLE public.reading_plan_release_sources
    DROP CONSTRAINT IF EXISTS reading_plan_release_sources_plan_id_fkey;

ALTER TABLE public.reading_plan_release_sources
    DROP COLUMN IF EXISTS plan_id;

-- 4. Canonical adoption receipts stay; drop only legacy Plan provenance.
DROP INDEX IF EXISTS public.ix_cbl_adoption_receipt_plan_id;

ALTER TABLE public.cbl_adoption_receipts
    DROP CONSTRAINT IF EXISTS cbl_adoption_receipts_plan_id_fkey;

ALTER TABLE public.cbl_adoption_receipts
    DROP COLUMN IF EXISTS plan_id;

-- 5. Drop the retired Plan/ContinuityRule/placement tables.
DROP TABLE IF EXISTS public.reading_plan_source_placements;
DROP TABLE IF EXISTS public.reading_plan_dependencies;
DROP TABLE IF EXISTS public.reading_plan_issues;
DROP TABLE IF EXISTS public.reading_plan_sources;
DROP TABLE IF EXISTS public.continuity_rule_selected_members;
DROP TABLE IF EXISTS public.continuity_rules;
DROP TABLE IF EXISTS public.continuity_plans;
