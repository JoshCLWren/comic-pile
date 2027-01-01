-- #7598: add real foreign keys for sc_thread_id and sc_issue_id in event_recommendation_contexts.
-- Preserve event rows by ensuring referential integrity; handle dead references by deleting invalid rows.
-- ON DELETE SET NULL preserves the event row while dropping only the dead link.
-- Indexes on FK columns for performance and constraint enforcement.

LOCK TABLE public.event_recommendation_contexts IN SHARE ROW EXCLUSIVE MODE;

-- Step 1: Make sc_thread_id nullable (it's currently NOT NULL) so we can use ON DELETE SET NULL
ALTER TABLE public.event_recommendation_contexts
    ALTER COLUMN sc_thread_id DROP NOT NULL;

-- Step 2: Nullify any orphaned sc_thread_id references
-- These are references to threads that no longer exist
UPDATE public.event_recommendation_contexts ec
   SET sc_thread_id = NULL
 FROM public.threads t
 WHERE ec.sc_thread_id = t.id
   AND NOT EXISTS (SELECT 1 FROM public.threads WHERE id = ec.sc_thread_id);

-- Step 3: Nullify any orphaned sc_issue_id references
-- These are references to issues that no longer exist
UPDATE public.event_recommendation_contexts ec
   SET sc_issue_id = NULL
 FROM public.issues i
 WHERE ec.sc_issue_id = i.id
   AND NOT EXISTS (SELECT 1 FROM public.issues WHERE id = ec.sc_issue_id);

-- Step 4: Add foreign key constraint for sc_thread_id with ON DELETE SET NULL
ALTER TABLE public.event_recommendation_contexts
    ADD CONSTRAINT event_recommendation_contexts_sc_thread_id_fkey
    FOREIGN KEY (sc_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

-- Step 5: Add index for sc_thread_id FK (required for FK enforcement)
CREATE INDEX ix_event_recommendation_contexts_sc_thread_id
    ON public.event_recommendation_contexts (sc_thread_id);

-- Step 6: Add foreign key constraint for sc_issue_id with ON DELETE SET NULL
ALTER TABLE public.event_recommendation_contexts
    ADD CONSTRAINT event_recommendation_contexts_sc_issue_id_fkey
    FOREIGN KEY (sc_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

-- Step 7: Add index for sc_issue_id FK
CREATE INDEX ix_event_recommendation_contexts_sc_issue_id
    ON public.event_recommendation_contexts (sc_issue_id);

-- Step 8: Remove legacy comments
COMMENT ON COLUMN public.event_recommendation_contexts.sc_thread_id IS NULL;
COMMENT ON COLUMN public.event_recommendation_contexts.sc_issue_id IS NULL;