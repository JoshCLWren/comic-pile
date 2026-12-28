-- #7924 (part of #7602): copy issue command key, event source, and
-- idempotency key from legacy JSON before the dual-writing code uses typed
-- columns. Fill only NULL columns. The original context and any columns
-- already written remain untouched. Invalid or out-of-range values abort
-- rather than being lost.
UPDATE public.events
   SET issue_command_key = context->>'issue_command_key'
 WHERE issue_command_key IS NULL
   AND context->>'issue_command_key' IS NOT NULL;

UPDATE public.events
   SET event_source = context->>'source'
 WHERE event_source IS NULL
   AND context->>'source' IS NOT NULL;

UPDATE public.events
   SET idempotency_key = context->>'idempotency_key'
 WHERE idempotency_key IS NULL
   AND context->>'idempotency_key' IS NOT NULL;
