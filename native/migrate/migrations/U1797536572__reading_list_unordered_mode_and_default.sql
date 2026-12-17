-- Add unordered personal reading-list mode and a per-user default for future
-- adopted/manual lists (#7229). Existing strict/loose rows remain valid.

ALTER TABLE public.custom_cbl_lists
    DROP CONSTRAINT IF EXISTS ck_custom_cbl_lists_mode;
ALTER TABLE public.custom_cbl_lists
    ALTER COLUMN mode TYPE character varying(9);
ALTER TABLE public.custom_cbl_lists
    ADD CONSTRAINT ck_custom_cbl_lists_mode
    CHECK ((mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));

ALTER TABLE public.global_cbl_definitions
    DROP CONSTRAINT IF EXISTS ck_global_cbl_definitions_mode;
ALTER TABLE public.global_cbl_definitions
    ALTER COLUMN mode TYPE character varying(9);
ALTER TABLE public.global_cbl_definitions
    ADD CONSTRAINT ck_global_cbl_definitions_mode
    CHECK ((mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));

ALTER TABLE public.user_preferences
    ADD COLUMN IF NOT EXISTS default_reading_list_mode character varying(9) NOT NULL DEFAULT 'strict';
ALTER TABLE public.user_preferences
    DROP CONSTRAINT IF EXISTS ck_user_preferences_default_reading_list_mode;
ALTER TABLE public.user_preferences
    ADD CONSTRAINT ck_user_preferences_default_reading_list_mode
    CHECK ((default_reading_list_mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));

-- Owner-directed: user 1 keeps explicit strict default.
UPDATE public.user_preferences
SET default_reading_list_mode = 'strict',
    updated_at = NOW()
WHERE user_id = 1;
