-- Per-reader switch for the special Roll faces (#7528, part of #7500).
--
-- Deep Cut and Finish Him! show on the die only when this switch is on. The
-- owner decided on 2026-12-20 to keep them off by default until they are
-- redesigned and explained, so every reader starts with comic faces only.
--
-- The PATCH /api/v2/users/me/preferences handler accepts only a JSON boolean
-- for this field.

ALTER TABLE public.user_preferences
    ADD COLUMN IF NOT EXISTS special_faces_enabled boolean NOT NULL DEFAULT false;
