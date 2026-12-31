-- #8311: Add real foreign keys for events legacy id columns
-- Add FK constraints and indexes for event columns that reference other tables
-- This migration adds real foreign keys with explicit ON DELETE policies
-- and removes legacy comments from event columns.

-- First, let's add indexes for each FK column
CREATE INDEX IF NOT EXISTS idx_events_snoozed_thread_id ON public.events(snoozed_thread_id);
CREATE INDEX IF NOT EXISTS idx_events_dice_command_thread_id ON public.events(dice_command_thread_id);
CREATE INDEX IF NOT EXISTS idx_events_dice_command_issue_id ON public.events(dice_command_issue_id);
CREATE INDEX IF NOT EXISTS idx_events_undo_snapshot_id ON public.events(undo_snapshot_id);
CREATE INDEX IF NOT EXISTS idx_events_repair_prerequisite_id ON public.events(repair_prerequisite_id);
CREATE INDEX IF NOT EXISTS idx_events_repair_list_id ON public.events(repair_list_id);
CREATE INDEX IF NOT EXISTS idx_events_repair_issue_id ON public.events(repair_issue_id);

-- Then add foreign key constraints with explicit ON DELETE policies
-- These represent the actual ownership relationships for each column

-- snoozed_thread_id references threads(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_snoozed_thread_id
FOREIGN KEY (snoozed_thread_id) REFERENCES public.threads(id)
ON DELETE CASCADE;

-- dice_command_thread_id references threads(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_dice_command_thread_id
FOREIGN KEY (dice_command_thread_id) REFERENCES public.threads(id)
ON DELETE CASCADE;

-- dice_command_issue_id references issues(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_dice_command_issue_id
FOREIGN KEY (dice_command_issue_id) REFERENCES public.issues(id)
ON DELETE CASCADE;

-- undo_snapshot_id references snapshots(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_undo_snapshot_id
FOREIGN KEY (undo_snapshot_id) REFERENCES public.snapshots(id)
ON DELETE CASCADE;

-- repair_prerequisite_id references repair_prerequisites(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_repair_prerequisite_id
FOREIGN KEY (repair_prerequisite_id) REFERENCES public.repair_prerequisites(id)
ON DELETE CASCADE;

-- repair_list_id references repair_lists(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_repair_list_id
FOREIGN KEY (repair_list_id) REFERENCES public.repair_lists(id)
ON DELETE CASCADE;

-- repair_issue_id references issues(id)
ALTER TABLE public.events
ADD CONSTRAINT fk_events_repair_issue_id
FOREIGN KEY (repair_issue_id) REFERENCES public.issues(id)
ON DELETE CASCADE;

-- Remove legacy comments from event columns
COMMENT ON COLUMN public.events.snoozed_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_thread_id IS NULL;
COMMENT ON COLUMN public.events.dice_command_issue_id IS NULL;
COMMENT ON COLUMN public.events.undo_snapshot_id IS NULL;
COMMENT ON COLUMN public.events.repair_prerequisite_id IS NULL;
COMMENT ON COLUMN public.events.repair_list_id IS NULL;
COMMENT ON COLUMN public.events.repair_issue_id IS NULL;

-- Also remove comments from archive table
COMMENT ON COLUMN public.reader_history_events_archive.snoozed_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_thread_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.dice_command_issue_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.undo_snapshot_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_prerequisite_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_list_id IS NULL;
COMMENT ON COLUMN public.reader_history_events_archive.repair_issue_id IS NULL;