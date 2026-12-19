-- #6518: authority and decision provenance for shared ComicVine mappings.
-- Only user 1 starts with edit authority. Other admins may be granted it later.
-- Existing trusted rows keep NULL decided_by_user_id, which marks their
-- provenance as legacy; lower-authority editors cannot replace them.

ALTER TABLE public.users
    ADD COLUMN IF NOT EXISTS can_edit_comicvine boolean NOT NULL DEFAULT false;

UPDATE public.users
SET can_edit_comicvine = true
WHERE id = 1 AND can_edit_comicvine IS DISTINCT FROM true;

ALTER TABLE public.global_comicvine_series_mappings
    ADD COLUMN IF NOT EXISTS decided_by_user_id integer,
    ADD COLUMN IF NOT EXISTS decided_at timestamp with time zone;

ALTER TABLE public.global_comicvine_issue_mappings
    ADD COLUMN IF NOT EXISTS decided_by_user_id integer,
    ADD COLUMN IF NOT EXISTS decided_at timestamp with time zone;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_series_decided_by_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_series_mappings
            ADD CONSTRAINT global_comicvine_series_decided_by_fkey
            FOREIGN KEY (decided_by_user_id) REFERENCES public.users(id) ON DELETE SET NULL;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_constraint WHERE conname = 'global_comicvine_issue_decided_by_fkey') THEN
        ALTER TABLE ONLY public.global_comicvine_issue_mappings
            ADD CONSTRAINT global_comicvine_issue_decided_by_fkey
            FOREIGN KEY (decided_by_user_id) REFERENCES public.users(id) ON DELETE SET NULL;
    END IF;
END $$;
