-- #8312 (part of #7598): reader_history_events_archive id columns are
-- immutable audit identities. The V24 archive rule states that archived facts
-- must survive deletion of the issue, thread, mapping or user they describe.
-- These columns carry the same legacy: #7598 marker as the live events table
-- id columns, but unlike those, they never get real foreign keys that block
-- deletion or erase history. Each column is marked 'archive-id' to document
-- the deliberate choice per DATABASE_DEFAULTS_ADR and schema-guard expectations.
--
-- Column semantics (all immutable audit identity - no live FK):
--   id                         -> events(id)              historical event identity
--   selected_thread_id         -> threads(id)             thread selected during roll/rate
--   thread_id                  -> threads(id)             thread owning the event
--   issue_id                   -> issues(id)              issue involved in event
--   source_roll_event_id       -> events(id)              roll event that generated this event
--   user_id                    -> users(id)               user who performed the action
--   linked_roll_event_id       -> events(id)              linked roll event (for recommendation)
--   rating_dice_event_id       -> events(id)              dice event for rating
--   undone_by_snapshot_id      -> snapshots(id)           undo snapshot that undid this event
--   session_id                 -> sessions(id)            session context for the event
--
-- All columns are documented as 'archive-id' to indicate intentional absence
-- of live foreign keys. The archive rows preserve history regardless of live
-- subject deletion.

LOCK TABLE public.reader_history_events_archive IN SHARE ROW EXCLUSIVE MODE;

COMMENT ON COLUMN public.reader_history_events_archive.id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.selected_thread_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.thread_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.issue_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.source_roll_event_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.user_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.linked_roll_event_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.rating_dice_event_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.undone_by_snapshot_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.session_id IS 'archive-id';