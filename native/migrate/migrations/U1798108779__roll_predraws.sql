-- #7507: one cached, single-use pre-drawn next Roll offer per reader per branch.
--
-- `roll_predraws` holds one pre-computed offer for a reader's next roll on a
-- branch, keyed by (user_id, branch). A writer upserts one row; `arm(branch)`
-- deletes that reader's other branches in one statement and marks this row
-- armed; `take_armed` atomically deletes and returns the armed row (single-use
-- even under two concurrent callers); `clear(user)` removes all of a reader's
-- pre-draws on sign-out or a pool reset.
--
-- DOWN / rollback (manual, one statement):
--   DROP TABLE public.roll_predraws;

CREATE TABLE public.roll_predraws (
    user_id integer NOT NULL,
    branch text NOT NULL,
    source_offer text,
    pool_version bigint NOT NULL DEFAULT 0 CHECK (pool_version >= 0),
    die integer NOT NULL CHECK (die IN (2, 4, 6, 8, 10, 12, 20)),
    thread_id integer REFERENCES public.threads(id) ON DELETE SET NULL,
    issue_id integer REFERENCES public.issues(id) ON DELETE SET NULL,
    sequence jsonb NOT NULL DEFAULT '[]'::jsonb,
    armed boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL DEFAULT CURRENT_TIMESTAMP,
    PRIMARY KEY (user_id, branch)
);
