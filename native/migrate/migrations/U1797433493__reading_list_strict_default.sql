-- Reading Lists default to strict order so a CBL source or other continuity
-- guide never starts loose unless the reader explicitly overrides it (#7226).
-- Only future inserts that omit the explicit mode rely on this default; existing
-- lists keep the mode the reader already saved.

ALTER TABLE public.custom_cbl_lists ALTER COLUMN mode SET DEFAULT 'strict';
ALTER TABLE public.global_cbl_definitions ALTER COLUMN mode SET DEFAULT 'strict';
