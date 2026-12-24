-- #7922 (part of #7602): add typed, nullable columns for the events.context
-- keys that queries read, so later child issues can move readers and writers
-- off the JSON column one key at a time.
--
-- This step only adds columns and indexes. No query or writer changes, and no
-- row is copied. The child that starts writing a column also copies its data,
-- so no reader depends on a column before it holds data.
--
-- `source` becomes `event_source`, because `source` alone is too generic.
-- docs/event-context-key-inventory.md lists every context key read.
--
-- Each statement is re-runnable. COMMENT ON replaces the comment in place.
ALTER TABLE public.events
    ADD COLUMN IF NOT EXISTS dice_command_key text,
    ADD COLUMN IF NOT EXISTS issue_command_key text,
    ADD COLUMN IF NOT EXISTS roll_offer_key text,
    ADD COLUMN IF NOT EXISTS idempotency_key text,
    ADD COLUMN IF NOT EXISTS event_source text,
    ADD COLUMN IF NOT EXISTS undone_by_snapshot_id integer,
    ADD COLUMN IF NOT EXISTS undo_of_issue_read_operation bigint;

-- Takes the place of the expression index ix_events_user_dice_command_key.
-- PostgreSQL treats NULLs as distinct, so rows with no key never conflict,
-- the same as that partial index. The old index stays until every reader
-- has moved to the column.
CREATE UNIQUE INDEX IF NOT EXISTS ux_events_user_dice_command_key
    ON public.events USING btree (user_id, dice_command_key);

-- Readers only look up rows that have the key.
CREATE INDEX IF NOT EXISTS ix_events_issue_command_key
    ON public.events USING btree (issue_command_key)
    WHERE issue_command_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS ix_events_roll_offer_key
    ON public.events USING btree (roll_offer_key)
    WHERE roll_offer_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS ix_events_idempotency_key
    ON public.events USING btree (idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS ix_events_event_source
    ON public.events USING btree (event_source)
    WHERE event_source IS NOT NULL;

CREATE INDEX IF NOT EXISTS ix_events_undone_by_snapshot_id
    ON public.events USING btree (undone_by_snapshot_id)
    WHERE undone_by_snapshot_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS ix_events_undo_of_issue_read_operation
    ON public.events USING btree (undo_of_issue_read_operation)
    WHERE undo_of_issue_read_operation IS NOT NULL;

-- undone_by_snapshot_id keeps the id of the undo snapshot that removed the
-- event. Undo deletes that snapshot right after it applies, and expired
-- snapshots are purged, so a foreign key would clear the marker (SET NULL) or
-- block the delete. #7602 owns the decision on this column.
COMMENT ON COLUMN public.events.undone_by_snapshot_id IS 'legacy: #7602';
