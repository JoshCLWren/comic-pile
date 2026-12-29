-- #7929 (final step of #7602): drop the expression index that enforced dice
-- command idempotency via events.context. Every reader and writer now uses the
-- typed dice_command_key column, and ux_events_user_dice_command_key (added by
-- U1798099651__event_typed_context_columns.sql) is the authoritative unique
-- index. events.context still holds the non-queried keys.
DROP INDEX IF EXISTS public.ix_events_user_dice_command_key;
