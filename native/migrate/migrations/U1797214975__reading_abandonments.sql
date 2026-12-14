-- #6745: durable, reversible abandonment of a personal Reading List or one
-- selected downstream reading branch.
--
-- An operation groups the reader's intent and provenance. Targets name the
-- exact Thread (whole series) or Issue (issue-scoped, when another commitment
-- shares the series) exclusions, and entries preserve the previous personal
-- list participation so restore is exact. Queue membership stays in threads /
-- queue_exclusion_groups; this migration adds no parallel queue.

CREATE TABLE public.reading_abandonment_operations (
    id integer NOT NULL,
    user_id integer NOT NULL,
    list_id integer NOT NULL,
    mode character varying(16) NOT NULL,
    anchor_issue_id integer,
    status character varying(16) DEFAULT 'committed'::character varying NOT NULL,
    scope_hash character varying(64) NOT NULL,
    queue_exclusion_group_id integer,
    preview json NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    restored_at timestamp with time zone,
    CONSTRAINT ck_reading_abandonment_operations_mode
        CHECK (((mode)::text = ANY ((ARRAY['whole_list'::character varying, 'branch'::character varying])::text[]))),
    CONSTRAINT ck_reading_abandonment_operations_status
        CHECK (((status)::text = ANY ((ARRAY['committed'::character varying, 'restored'::character varying])::text[]))),
    CONSTRAINT ck_reading_abandonment_operations_anchor CHECK (
        ((mode)::text = 'whole_list'::text AND anchor_issue_id IS NULL)
        OR ((mode)::text = 'branch'::text AND anchor_issue_id IS NOT NULL)
    )
);

CREATE SEQUENCE public.reading_abandonment_operations_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE public.reading_abandonment_operations_id_seq
    OWNED BY public.reading_abandonment_operations.id;

ALTER TABLE ONLY public.reading_abandonment_operations
    ALTER COLUMN id SET DEFAULT nextval('public.reading_abandonment_operations_id_seq'::regclass);

ALTER TABLE ONLY public.reading_abandonment_operations
    ADD CONSTRAINT reading_abandonment_operations_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.reading_abandonment_operations
    ADD CONSTRAINT reading_abandonment_operations_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.reading_abandonment_operations
    ADD CONSTRAINT reading_abandonment_operations_queue_exclusion_group_id_fkey
    FOREIGN KEY (queue_exclusion_group_id) REFERENCES public.queue_exclusion_groups(id) ON DELETE SET NULL;

CREATE INDEX ix_reading_abandonment_operations_user_id
    ON public.reading_abandonment_operations USING btree (user_id);

CREATE UNIQUE INDEX uq_reading_abandonment_operations_active
    ON public.reading_abandonment_operations
    USING btree (user_id, list_id, mode, COALESCE(anchor_issue_id, 0), scope_hash)
    WHERE ((status)::text = 'committed'::text);

CREATE TABLE public.reading_abandonment_targets (
    id integer NOT NULL,
    operation_id integer NOT NULL,
    thread_id integer NOT NULL,
    issue_id integer,
    scope character varying(8) NOT NULL,
    collection_exclusion_id integer,
    was_active_queue boolean DEFAULT false NOT NULL,
    restored_at timestamp with time zone,
    CONSTRAINT ck_reading_abandonment_targets_scope
        CHECK (((scope)::text = ANY ((ARRAY['series'::character varying, 'issue'::character varying])::text[]))),
    CONSTRAINT ck_reading_abandonment_targets_shape CHECK (
        (((scope)::text = 'series'::text) AND issue_id IS NULL)
        OR (((scope)::text = 'issue'::text) AND issue_id IS NOT NULL)
    )
);

CREATE SEQUENCE public.reading_abandonment_targets_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE public.reading_abandonment_targets_id_seq
    OWNED BY public.reading_abandonment_targets.id;

ALTER TABLE ONLY public.reading_abandonment_targets
    ALTER COLUMN id SET DEFAULT nextval('public.reading_abandonment_targets_id_seq'::regclass);

ALTER TABLE ONLY public.reading_abandonment_targets
    ADD CONSTRAINT reading_abandonment_targets_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.reading_abandonment_targets
    ADD CONSTRAINT reading_abandonment_targets_operation_id_fkey
    FOREIGN KEY (operation_id) REFERENCES public.reading_abandonment_operations(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.reading_abandonment_targets
    ADD CONSTRAINT reading_abandonment_targets_collection_exclusion_id_fkey
    FOREIGN KEY (collection_exclusion_id) REFERENCES public.collection_exclusions(id) ON DELETE SET NULL;

CREATE UNIQUE INDEX uq_reading_abandonment_targets_target
    ON public.reading_abandonment_targets
    USING btree (operation_id, thread_id, COALESCE(issue_id, 0));

CREATE TABLE public.reading_abandonment_entries (
    id integer NOT NULL,
    operation_id integer NOT NULL,
    entry_id integer NOT NULL,
    previous_skipped boolean NOT NULL,
    restored_at timestamp with time zone
);

CREATE SEQUENCE public.reading_abandonment_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

ALTER SEQUENCE public.reading_abandonment_entries_id_seq
    OWNED BY public.reading_abandonment_entries.id;

ALTER TABLE ONLY public.reading_abandonment_entries
    ALTER COLUMN id SET DEFAULT nextval('public.reading_abandonment_entries_id_seq'::regclass);

ALTER TABLE ONLY public.reading_abandonment_entries
    ADD CONSTRAINT reading_abandonment_entries_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.reading_abandonment_entries
    ADD CONSTRAINT reading_abandonment_entries_operation_id_fkey
    FOREIGN KEY (operation_id) REFERENCES public.reading_abandonment_operations(id) ON DELETE CASCADE;

CREATE UNIQUE INDEX uq_reading_abandonment_entries_entry
    ON public.reading_abandonment_entries
    USING btree (operation_id, entry_id);
