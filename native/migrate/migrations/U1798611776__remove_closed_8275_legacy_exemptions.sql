-- #8275 is closed. These id columns still lack FKs and are owned by #7598.
COMMENT ON COLUMN public.events.snoozed_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.dice_command_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.dice_command_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.undo_snapshot_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.repair_prerequisite_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.repair_list_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.repair_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS 'legacy: #7598';
