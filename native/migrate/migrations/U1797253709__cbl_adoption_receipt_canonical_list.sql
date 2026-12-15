-- #6509: a CBL adoption receipt identifies the canonical Reading List, not a
-- legacy continuity Plan. New receipts leave plan_id NULL and record the
-- owner-scoped list instead; old receipts keep their Plan provenance until the
-- storage-retirement issue removes it.
ALTER TABLE public.cbl_adoption_receipts
    ALTER COLUMN plan_id DROP NOT NULL;

ALTER TABLE public.cbl_adoption_receipts
    ADD COLUMN IF NOT EXISTS custom_cbl_list_id integer;

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT cbl_adoption_receipts_custom_cbl_list_id_fkey
    FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

CREATE INDEX IF NOT EXISTS ix_cbl_adoption_receipt_custom_cbl_list_id
    ON public.cbl_adoption_receipts USING btree (custom_cbl_list_id);
