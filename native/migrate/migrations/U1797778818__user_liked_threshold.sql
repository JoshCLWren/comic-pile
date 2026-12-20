-- Per-reader liked threshold for Roll (#7504, part of #7500).
--
-- A Roll rating at or above this value steps the die down and moves the
-- series to the front of the queue. A lower rating steps the die up and seats
-- the series beyond the roll pool. The default 4.0 is the boundary that the
-- die ladder and the queue placement used before this column existed, so every
-- existing reader keeps the same behavior.
--
-- Values run from 0.5 to 5.0 in steps of 0.5, the same scale as a rating.
-- The PATCH /api/v2/users/me/preferences handler applies the same rule.

ALTER TABLE public.user_preferences
    ADD COLUMN IF NOT EXISTS liked_threshold numeric(2,1) NOT NULL DEFAULT 4.0;

ALTER TABLE public.user_preferences
    DROP CONSTRAINT IF EXISTS ck_user_preferences_liked_threshold;
ALTER TABLE public.user_preferences
    ADD CONSTRAINT ck_user_preferences_liked_threshold
    CHECK (
        liked_threshold BETWEEN 0.5 AND 5.0
        AND liked_threshold * 2 = trunc(liked_threshold * 2)
    );
