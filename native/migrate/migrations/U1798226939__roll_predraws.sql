-- Roll pre-draw storage: one row per branch per user (#7507).
-- Rollback: DROP TABLE IF EXISTS public.roll_predraws;
CREATE TABLE public.roll_predraws (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    branch text NOT NULL CHECK (branch IN ('fresh', 'liked', 'not_liked', 'snooze')),
    source_offer integer NULL REFERENCES public.events(id) ON DELETE SET NULL,
    pool_version bigint NOT NULL,
    die integer NOT NULL,
    thread_id integer NOT NULL REFERENCES public.threads(id) ON DELETE CASCADE,
    issue_id integer NULL REFERENCES public.issues(id) ON DELETE SET NULL,
    sequence jsonb NOT NULL,
    armed boolean NOT NULL DEFAULT false,
    created_at timestamp with time zone NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, branch)
);

COMMENT ON COLUMN public.roll_predraws.sequence IS 'legacy: #7507';

CREATE INDEX roll_predraws_thread_id_idx ON public.roll_predraws (thread_id);
CREATE INDEX roll_predraws_issue_id_idx ON public.roll_predraws (issue_id);
CREATE INDEX roll_predraws_source_offer_idx ON public.roll_predraws (source_offer);
