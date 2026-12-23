-- #7507: storage for pre-drawn next rolls (one row per reader branch).
--
-- Schema and repository only: no behavior change. The next roll result is
-- stored ahead of time for each possible branch so the click is a cheap commit.

CREATE TABLE public.roll_predraws (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    branch text NOT NULL CHECK (branch IN ('fresh', 'liked', 'not_liked', 'snooze')),
    source_offer bigint NULL,
    pool_version bigint NOT NULL,
    die integer NOT NULL,
    thread_id integer NOT NULL,
    issue_id integer NULL,
    sequence jsonb NOT NULL,
    armed boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, branch)
);
