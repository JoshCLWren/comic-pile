-- #7598: add real foreign keys for sc_thread_id and sc_issue_id in event_recommendation_contexts.
-- Preserve event rows by ensuring referential integrity; handle dead references by deleting invalid rows.
-- ON DELETE SET NULL preserves the event row while dropping only the dead link.
-- Indexes on FK columns for performance and constraint enforcement.
LOCK TABLE public.event_recommendation_contexts IN SHARE ROW EXCLUSIVE MODE;

DO $$
DECLARE
    invalid_thread_id bigint;
    invalid_issue_id integer;
    thread_count bigint;
    issue_count integer;
BEGIN
    -- Nullify invalid sc_thread_id references (ON DELETE SET NULL will handle future deletes)
    UPDATE public.event_recommendation_contexts ec
    SET sc_thread_id = NULL
    FROM public.threads t
    WHERE ec.sc_thread_id IS NOT NULL
      AND t.id IS NULL
      AND ec.sc_thread_id != t.id;  -- This condition is redundant but explicit
    GET DIAGNOSTICS thread_count = ROW_COUNT;
    RAISE NOTICE 'event_recommendation_contexts: % invalid sc_thread_id references nulled', thread_count;

    -- Nullify invalid sc_issue_id references (ON DELETE SET NULL will handle future deletes)
    UPDATE public.event_recommendation_contexts ec
    SET sc_issue_id = NULL
    FROM public.issues i
    WHERE ec.sc_issue_id IS NOT NULL
      AND i.id IS NULL
      AND ec.sc_issue_id != i.id;  -- This condition is redundant but explicit
    GET DIAGNOSTICS issue_count = ROW_COUNT;
    RAISE NOTICE 'event_recommendation_contexts: % invalid sc_issue_id references nulled', issue_count;
END $$;

-- Add foreign key constraint for sc_thread_id with ON DELETE SET NULL
ALTER TABLE public.event_recommendation_contexts
ADD CONSTRAINT event_recommendation_contexts_sc_thread_id_fkey
FOREIGN KEY (sc_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

-- Add index for sc_thread_id FK
CREATE INDEX ix_event_recommendation_contexts_sc_thread_id
ON public.event_recommendation_contexts (sc_thread_id);

-- Add foreign key constraint for sc_issue_id with ON DELETE SET NULL
ALTER TABLE public.event_recommendation_contexts
ADD CONSTRAINT event_recommendation_contexts_sc_issue_id_fkey
FOREIGN KEY (sc_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

-- Add index for sc_issue_id FK
CREATE INDEX ix_event_recommendation_contexts_sc_issue_id
ON public.event_recommendation_contexts (sc_issue_id);

-- Remove legacy comments
COMMENT ON COLUMN public.event_recommendation_contexts.sc_thread_id IS NULL;
COMMENT ON COLUMN public.event_recommendation_contexts.sc_issue_id IS NULL;