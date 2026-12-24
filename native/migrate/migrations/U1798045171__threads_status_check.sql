ALTER TABLE public.threads
    ADD CONSTRAINT ck_threads_status
    CHECK (status IN ('active', 'completed', 'excluded'));
