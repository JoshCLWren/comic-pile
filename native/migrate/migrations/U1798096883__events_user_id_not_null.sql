-- #7910: every event row has an owner.
-- Production, read only, 2026-12-24: 195 rows have no user_id. All 195 are
-- 'delete' rows from 2026-01-11 to 2026-10-31. None has a thread, issue,
-- selected thread, source roll or context, so no owner can be found. No
-- other event points at them. Since 2026-11-01 the trg_assign_event_owner
-- trigger refuses an insert with no owner, so no new rows of this kind exist.
-- The reader history trigger copies each removed row to reader_history_records.
-- Any other row with no owner makes SET NOT NULL fail, and the whole file
-- rolls back.
DELETE FROM public.events
WHERE user_id IS NULL
  AND type = 'delete'
  AND thread_id IS NULL
  AND selected_thread_id IS NULL
  AND issue_id IS NULL
  AND source_roll_event_id IS NULL;

ALTER TABLE public.events ALTER COLUMN user_id SET NOT NULL;
