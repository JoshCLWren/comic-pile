-- #7598: reading_abandonment_entries.entry_id is a real foreign key. An
-- entry record names a custom_cbl_entry whose previous participation it
-- preserves; the entry is an owned row, so deleting the entry cascades to the
-- record. Never erase or reinterpret existing orphans: if any entry_id names
-- no entry, stop and report the count with no rows changed, following the
-- collection-exclusions slice (#7969).
LOCK TABLE public.reading_abandonment_entries IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    missing_entries bigint;
BEGIN
    SELECT count(*) INTO missing_entries
    FROM public.reading_abandonment_entries e
    WHERE NOT EXISTS (SELECT 1 FROM public.custom_cbl_entries ce WHERE ce.id = e.entry_id);
    IF missing_entries <> 0 THEN
        RAISE EXCEPTION 'reading_abandonment_entries orphan entries: % entry_id; no rows changed',
            missing_entries;
    END IF;
END
$$;

ALTER TABLE public.reading_abandonment_entries
    ADD CONSTRAINT reading_abandonment_entries_entry_id_fkey
        FOREIGN KEY (entry_id) REFERENCES public.custom_cbl_entries(id) ON DELETE CASCADE;

CREATE INDEX ix_reading_abandonment_entries_entry_id
    ON public.reading_abandonment_entries(entry_id);
COMMENT ON COLUMN public.reading_abandonment_entries.entry_id IS NULL;
