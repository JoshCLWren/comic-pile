-- #8312: Constrain reader_history_events_archive legacy #7598 id columns with
-- history-preserving semantics.
--
-- All id columns on reader_history_events_archive are immutable audit
-- identities: they name live rows at archive time but must survive deletion
-- of those live rows (V24 archive rule). No FK constraints are added.
-- Replace the legacy: #7598 markers with the deliberate archive-id marker
-- recognized by the schema guard for append-only archive identity columns.

-- Archive identity columns (primary key and live-subject references)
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
COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS 'archive-id';
COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS 'archive-id';

-- No indexes are added for archive-id columns: they are not FKs and are
-- not used for lookups in reader paths. The existing primary key on
-- history_record_id covers all access patterns.