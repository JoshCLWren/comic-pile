ALTER TABLE public.issues
    ADD CONSTRAINT ck_issues_status CHECK (status IN ('read', 'unread'));
