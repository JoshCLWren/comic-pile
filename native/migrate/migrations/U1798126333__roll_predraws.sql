-- #7507 (part 1/4): one row per reader per roll branch, storing each
--   pre-drawn next roll so a roll click is a cheap commit.
--   Scope of this issue: schema + repository only, no behavior change.

CREATE TABLE public.roll_predraws (
    user_id bigint NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    branch text NOT NULL
        CHECK (branch = ANY (ARRAY[
            'fresh'::text,
            'liked'::text,
            'not_liked'::text,
            'snooze'::text
        ])),
    source_offer bigint NULL,
    pool_version bigint NOT NULL,
    die int NOT NULL,
    thread_id int NOT NULL,
    issue_id int NULL,
    sequence jsonb NOT NULL,
    armed boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT roll_predraws_pkey PRIMARY KEY (user_id, branch)
);

-- Index for quick lookup by branch when drawing
CREATE INDEX IF NOT EXISTS idx_roll_predraws_branch ON public.roll_predraws (branch, armed DESC);

-- Index for quick lookup by user when clearing
CREATE INDEX IF NOT EXISTS idx_roll_predraws_user ON public.roll_predraws (user_id);
