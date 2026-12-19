-- Following a series belongs to the thread, not to a Reading List or the
-- retired Reading Plan product (#7406). One follow per thread and confirmed
-- ComicVine volume. `append_list_id` optionally names the reader's Reading
-- List that also receives newly released issues; a follow made from the
-- thread has none.
--
-- Expand step only: reading_plan_release_sources stays in place so the
-- previous deployment keeps working until this code is live, and is dropped
-- by a later migration.
CREATE TABLE public.thread_release_follows (
    id integer NOT NULL,
    thread_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    append_list_id integer,
    enabled boolean DEFAULT true NOT NULL,
    last_synced_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE SEQUENCE public.thread_release_follows_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE public.thread_release_follows_id_seq
    OWNED BY public.thread_release_follows.id;

ALTER TABLE ONLY public.thread_release_follows
    ALTER COLUMN id SET DEFAULT nextval('public.thread_release_follows_id_seq'::regclass);

ALTER TABLE ONLY public.thread_release_follows
    ADD CONSTRAINT thread_release_follows_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.thread_release_follows
    ADD CONSTRAINT uq_thread_release_follow UNIQUE (thread_id, external_identity_id);

ALTER TABLE ONLY public.thread_release_follows
    ADD CONSTRAINT thread_release_follows_thread_id_fkey
    FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.thread_release_follows
    ADD CONSTRAINT thread_release_follows_external_identity_id_fkey
    FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.thread_release_follows
    ADD CONSTRAINT thread_release_follows_append_list_id_fkey
    FOREIGN KEY (append_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

CREATE INDEX ix_thread_release_follows_enabled
    ON public.thread_release_follows USING btree (enabled, last_synced_at);

-- Copy every list-linked subscription whose list and thread share an owner.
-- Rows detached from any list (legacy Plan provenance only) never ran and are
-- not copied. Several lists following one thread and volume collapse to one
-- follow: an enabled row first, then the most recently updated, then the
-- oldest id, keeping that row's list, stamp and timestamps.
INSERT INTO public.thread_release_follows
    (thread_id, external_identity_id, append_list_id, enabled, last_synced_at, created_at, updated_at)
SELECT DISTINCT ON (rps.thread_id, rps.external_identity_id)
       rps.thread_id,
       rps.external_identity_id,
       rps.custom_cbl_list_id,
       rps.enabled,
       rps.last_synced_at,
       rps.created_at,
       rps.updated_at
FROM public.reading_plan_release_sources rps
JOIN public.threads t ON t.id = rps.thread_id
JOIN public.custom_cbl_lists l ON l.id = rps.custom_cbl_list_id AND l.user_id = t.user_id
ORDER BY rps.thread_id, rps.external_identity_id,
         rps.enabled DESC, rps.updated_at DESC NULLS LAST, rps.id;
