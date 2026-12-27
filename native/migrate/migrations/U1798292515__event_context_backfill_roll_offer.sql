-- #7925: fill typed keys without changing their legacy JSON values.
-- Safe to rerun; new writers keep both representations current.
UPDATE public.events
   SET roll_offer_key = context->>'roll_offer_key'
 WHERE type = 'roll'
   AND roll_offer_key IS NULL
   AND context->>'roll_offer_key' IS NOT NULL;

UPDATE public.events
   SET dice_command_key = context->>'dice_command_key'
 WHERE type = 'unsnooze'
   AND dice_command_key IS NULL
   AND context->>'dice_command_key' IS NOT NULL;
