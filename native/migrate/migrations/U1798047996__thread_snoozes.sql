-- No backfill: U1797800098 removed sessions.snoozed_thread_ids; existing
-- browser-cookie snoozes remain client state until their local-midnight expiry.
-- The typed write path owns expiry deletion in the same transaction as writes.
CREATE TABLE public.thread_snoozes (
    user_id integer NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    thread_id integer NOT NULL REFERENCES public.threads(id) ON DELETE CASCADE,
    snoozed_at timestamptz NOT NULL DEFAULT now(),
    snoozed_until timestamptz NOT NULL,
    PRIMARY KEY (user_id, thread_id)
);

CREATE INDEX ix_thread_snoozes_user_until
    ON public.thread_snoozes (user_id, snoozed_until);
CREATE INDEX ix_thread_snoozes_thread
    ON public.thread_snoozes (thread_id);
