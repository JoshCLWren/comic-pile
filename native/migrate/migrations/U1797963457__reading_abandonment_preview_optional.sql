-- #7662: the abandonment commit no longer writes
-- reading_abandonment_operations.preview; the typed preview tables are the
-- canonical persisted copy (#7652). The legacy column stays until its own
-- drop migration, but a new operation leaves it NULL, so it must not be
-- required.
ALTER TABLE public.reading_abandonment_operations
    ALTER COLUMN preview DROP NOT NULL;
