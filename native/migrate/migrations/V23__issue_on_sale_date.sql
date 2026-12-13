-- #6656: an optional, reader-entered, exact on-sale day for a canonical issue.
-- Date-only and independent of ComicVine. Existing rows stay NULL (unknown);
-- no date is fabricated, inferred or backfilled here.
ALTER TABLE public.issues ADD COLUMN IF NOT EXISTS on_sale_date date;
