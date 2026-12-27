-- #7923 (part of #7602): copy the legacy undo and dice keys before the
-- dual-writing code uses typed dice receipts. Fill only NULL columns. The
-- original context and any columns already written remain untouched.
-- Invalid or out-of-range integer values abort rather than being lost.
UPDATE public.events
   SET undone_by_snapshot_id = (context->>'undone_by_snapshot_id')::integer
 WHERE undone_by_snapshot_id IS NULL
   AND context->>'undone_by_snapshot_id' IS NOT NULL;

UPDATE public.events
   SET undo_of_issue_read_operation = (context->>'undo_of_issue_read_operation')::bigint
 WHERE undo_of_issue_read_operation IS NULL
   AND context->>'undo_of_issue_read_operation' IS NOT NULL;

UPDATE public.events
   SET dice_command_key = context->>'dice_command_key'
 WHERE dice_command_key IS NULL
   AND context->>'dice_command_key' IS NOT NULL;
