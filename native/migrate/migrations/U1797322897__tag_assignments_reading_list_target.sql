-- #6509: tag assignments target canonical Reading Lists, not legacy Plans.
--
-- The legacy ContinuityPlan tag target resolves membership through
-- continuity_plans / reading_plan_issues / reading_plan_sources. Adoption
-- and release sync no longer write those tables, so every surviving tag
-- consumer must key on the canonical list instead. This migration moves
-- the durable data in one transaction, before the consumers switch:
--
-- 1. A legacy Plan that bridges to exactly one owned Reading List (via
--    reading_plan_sources) keeps its tags on that canonical list.
-- 2. A legacy Plan with no bridge to an owned list keeps its tags as the
--    historical 'ContinuityPlan' rows: no canonical list can be proven by
--    stable ID, so nothing is guessed. The rows stay readable (and
--    removable) until the storage-retirement issue drops legacy storage.
-- 3. When a tag reaches the same canonical list through several legacy
--    Plans, the earliest assignment is kept.
--
-- Nothing is deleted here except the ambiguous duplicates collapsed by
-- rule 3; issue/thread assignments and tag visibility are untouched.

WITH bridged AS (
    SELECT s.plan_id,
           min(s.custom_cbl_list_id) AS list_id,
           count(DISTINCT s.custom_cbl_list_id) AS distinct_lists
    FROM public.reading_plan_sources s
    JOIN public.continuity_plans cp ON cp.id = s.plan_id
    JOIN public.custom_cbl_lists l
      ON l.id = s.custom_cbl_list_id AND l.user_id = cp.user_id
    WHERE s.custom_cbl_list_id IS NOT NULL
    GROUP BY s.plan_id
    HAVING count(DISTINCT s.custom_cbl_list_id) = 1
),
candidates AS (
    SELECT ta.id,
           ta.tag_id,
           b.list_id AS new_target_id,
           row_number() OVER (
               PARTITION BY ta.tag_id, b.list_id
               ORDER BY ta.created_at, ta.id
           ) AS rank
    FROM public.tag_assignments ta
    JOIN bridged b ON b.plan_id = ta.target_id
    WHERE ta.target_type = 'ContinuityPlan'
)
UPDATE public.tag_assignments ta
SET target_type = 'ReadingList',
    target_id = candidates.new_target_id
FROM candidates
WHERE ta.id = candidates.id
  AND candidates.rank = 1;

WITH bridged AS (
    SELECT s.plan_id,
           min(s.custom_cbl_list_id) AS list_id
    FROM public.reading_plan_sources s
    JOIN public.continuity_plans cp ON cp.id = s.plan_id
    JOIN public.custom_cbl_lists l
      ON l.id = s.custom_cbl_list_id AND l.user_id = cp.user_id
    WHERE s.custom_cbl_list_id IS NOT NULL
    GROUP BY s.plan_id
    HAVING count(DISTINCT s.custom_cbl_list_id) = 1
),
ranked AS (
    SELECT ta.id,
           row_number() OVER (
               PARTITION BY ta.tag_id, b.list_id
               ORDER BY ta.created_at, ta.id
           ) AS rank
    FROM public.tag_assignments ta
    JOIN bridged b ON b.plan_id = ta.target_id
    WHERE ta.target_type = 'ContinuityPlan'
)
DELETE FROM public.tag_assignments ta
USING ranked
WHERE ta.id = ranked.id
  AND ranked.rank > 1;
