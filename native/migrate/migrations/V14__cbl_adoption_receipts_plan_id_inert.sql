-- #3677: CBL adoption no longer writes or executes legacy Plans, so the
-- adoption receipt cannot reference one. Make the legacy column inert now;
-- dropping the column and its index is the separately gated storage
-- retirement pass (#3679).
ALTER TABLE public.cbl_adoption_receipts
    ALTER COLUMN plan_id DROP NOT NULL;