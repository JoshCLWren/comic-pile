-- Link activity companions to their durable events by identity instead of
-- re-matching JSON context keys on every Activity page read (#7587).
--
-- linked_roll_event_id: the Roll offer event a snooze was written with.
-- rating_dice_event_id: the dice `rate` event an issue rating receipt stepped.
--
-- Both are nullable: legacy rows and rows whose companion was deleted keep no
-- link, and the Activity query preserves its LEFT JOIN behavior for them.
ALTER TABLE public.events
    ADD COLUMN linked_roll_event_id integer REFERENCES public.events(id) ON DELETE SET NULL,
    ADD COLUMN rating_dice_event_id integer REFERENCES public.events(id) ON DELETE SET NULL;

-- Only linked rows are ever read through these columns.
CREATE INDEX ix_events_linked_roll_event_id
    ON public.events USING btree (linked_roll_event_id)
    WHERE linked_roll_event_id IS NOT NULL;

CREATE INDEX ix_events_rating_dice_event_id
    ON public.events USING btree (rating_dice_event_id)
    WHERE rating_dice_event_id IS NOT NULL;

-- event-links: backfill
-- One-time copy of the exact read-time rules the Activity page used before this
-- migration (both CTEs of ACTIVITY_PAGE_SQL). The `IS NULL` guards make each
-- statement re-runnable: it only fills unlinked rows and never overwrites a
-- link a writer already set or cleared.
--
-- snooze_rolls: same owner, roll at or before the snooze, matching offer key;
-- DISTINCT ON (snooze.id) with ORDER BY roll.timestamp DESC, roll.id DESC picks
-- the newest candidate, exactly as the old join did.
WITH snooze_rolls AS (
    SELECT DISTINCT ON (snooze.id) snooze.id AS snooze_id, roll.id AS roll_id
      FROM public.events snooze
      JOIN public.events roll
        ON roll.user_id = snooze.user_id
       AND roll.timestamp <= snooze.timestamp
       AND roll.type = 'roll'
       AND roll.context->>'roll_offer_key' IS NOT NULL
       AND (roll.context->>'roll_offer_key') || '-snooze'
           = snooze.context->>'dice_command_key'
     WHERE snooze.type = 'snooze'
       AND snooze.context->>'dice_command_key' LIKE '%-snooze'
       AND snooze.linked_roll_event_id IS NULL
     ORDER BY snooze.id, roll.timestamp DESC, roll.id DESC
)
UPDATE public.events target
   SET linked_roll_event_id = snooze_rolls.roll_id
  FROM snooze_rolls
 WHERE target.id = snooze_rolls.snooze_id;

-- rating_pairs: same owner and issue, dice step of the receipt's command key;
-- DISTINCT ON (receipt.id) with ORDER BY dice.id picks the lowest dice id,
-- exactly as the old join did.
WITH rating_pairs AS (
    SELECT DISTINCT ON (receipt.id) receipt.id AS receipt_id, dice.id AS dice_id
      FROM public.events receipt
      JOIN public.events dice
        ON dice.user_id = receipt.user_id
       AND dice.type = 'rate'
       AND dice.issue_id = receipt.issue_id
       AND dice.thread_id IS NOT NULL
       AND dice.context->>'dice_command_key' LIKE 'roll-rating-%'
       AND 'roll-rating-' || dice.thread_id || '-' || (receipt.context->>'issue_command_key')
           = dice.context->>'dice_command_key'
     WHERE receipt.type IN ('rate', 'issue_command', 'issue_unread')
       AND receipt.issue_id IS NOT NULL
       AND receipt.context->>'issue_command_key' IS NOT NULL
       AND receipt.rating_dice_event_id IS NULL
     ORDER BY receipt.id, dice.id
)
UPDATE public.events target
   SET rating_dice_event_id = rating_pairs.dice_id
  FROM rating_pairs
 WHERE target.id = rating_pairs.receipt_id;
