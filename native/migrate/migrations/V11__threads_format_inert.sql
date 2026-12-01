-- #6088: make threads.format inert before the backend retirement stops
-- supplying it. The column stays in place (dropping it is the separately gated
-- destructive step); writers no longer need to provide a format and existing
-- rows keep their historical values.
ALTER TABLE public.threads ALTER COLUMN format DROP NOT NULL;
ALTER TABLE public.threads ALTER COLUMN format SET DEFAULT 'Comic';
