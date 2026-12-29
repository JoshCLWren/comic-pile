-- Per-user selection animation preference for Roll (#8125).
-- Stored as a constrained text value; unlocks are computed from history.
-- Default is auto (rotate among unlocked non-die animations).

ALTER TABLE public.user_preferences
    ADD COLUMN IF NOT EXISTS selection_animation_preference character varying(16);

ALTER TABLE public.user_preferences
    DROP CONSTRAINT IF EXISTS ck_user_preferences_selection_animation_preference;

ALTER TABLE public.user_preferences
    ADD CONSTRAINT ck_user_preferences_selection_animation_preference
    CHECK ((selection_animation_preference)::text = ANY (
        ARRAY['auto'::text, 'die'::text, 'wheel'::text, 'longbox'::text, 'deck'::text, 'grid'::text]
    ));
