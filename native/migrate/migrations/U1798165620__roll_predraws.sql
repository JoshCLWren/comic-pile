-- #7507: one row per branch for pre-drawn next rolls.
--
-- Each reader stores up to four pre-drawn offers (fresh, liked, not_liked,
-- snooze). The click is then a cheap `take_armed` instead of re-loading
-- every input the draw needs.
--
-- pool_version comes from roll_pool_version() at draw time so the browser can
-- validate the pre-drawn set against the same cheap ETag as
-- GET /api/v2/roll/eligible-issue-ids (#7501).
--
-- Down / rollback:
--   DROP TABLE public.roll_predraws;

CREATE TABLE public.roll_predraws (
    user_id      bigint NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    branch       text NOT NULL CHECK (branch IN ('fresh','liked','not_liked','snooze')),
    source_offer bigint NULL,
    pool_version bigint NOT NULL,
    die          int NOT NULL,
    thread_id    int NOT NULL,
    issue_id     int NULL,
    sequence     jsonb NOT NULL,
    armed        boolean NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, branch)
);
