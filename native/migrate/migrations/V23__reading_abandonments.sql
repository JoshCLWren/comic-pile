-- #6746: durable, reversible stop-reading operations behind the unified
-- "Stop reading" / "Abandon remaining list" / "Abandon downstream branch"
-- actions. An operation groups one canonical transactional commit: the exact
-- series (whole publishing series) or issue-scoped targets it stopped, the
-- collection exclusions it created, the queue state it changed, and the
-- personal Reading List entries it newly skipped, so restore is exact and
-- grouped. Queue membership itself stays in threads / queue_exclusion_groups;
-- this migration adds no parallel queue and no second reading-order system.

CREATE TABLE public.reading_abandonment_operations (
    id integer NOT NULL,
    user_id integer NOT NULL,
    mode character varying(16) NOT NULL,
    list_id integer,
    anchor_issue_id integer,
    scope_hash character varying(64) NOT NULL,
    queue_exclusion_group_id integer,
    preview json NOT NULL,
    status character varying(16) DEFAULT 'committed'::character varying NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    restored_at timestamp with time zone,
    CONSTRAINT ck_reading_abandonment_operations_mode
        CHECK (((mode)::text = ANY ((ARRAY['series'::character varying, 'whole_list'::character varying, 'branch'::character varying])::text[]))),
    CONSTRAINT ck_reading_abandonment_operations_status
        CHECK (((status)::text = ANY ((ARRAY['committed'::character varying, 'restored'::character varying])::text[]))),
    CONSTRAINT ck_reading_abandonment_operations_target CHECK (
        ((mode)::text = 'series'::text AND list_id IS NULL AND anchor_issue_id IS NULL)
        OR ((mode)::text = 'whole_list'::text AND list_id IS NOT NULL AND anchor_issue_id IS NULL)
        OR ((mode)::text = 'branch'::text AND list_id IS NOT NULL AND anchor_issue_id IS NOT NULL)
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

CREATE TABLE public.reading_abandonment_targets (
    id integer NOT NULL,
    operation_id integer NOT NULL,
    thread_id integer NOT NULL,
    issue_id integer,
    scope character varying(8) NOT NULL,
    collection_exclusion_id integer,
    exclusion_created boolean DEFAULT false NOT NULL,
    was_active_queue boolean DEFAULT false NOT NULL,
    skipped_entry_ids json DEFAULT '[]'::json NOT NULL,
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

CREATE INDEX ix_reading_abandonment_targets_operation_id
    ON public.reading_abandonment_targets USING btree (operation_id);
