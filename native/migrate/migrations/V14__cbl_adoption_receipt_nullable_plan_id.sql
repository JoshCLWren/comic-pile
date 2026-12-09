-- #3677: CBL adoption no longer creates/updates legacy continuity plans.
-- The receipt keeps the canonical list response for replay, but it no longer has
-- a plan row to reference.
ALTER TABLE public.cbl_adoption_receipts
    ALTER COLUMN plan_id DROP NOT NULL;
