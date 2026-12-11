-- #6510: persistent reader-owned Roll include/exclude tag constraints.
--
-- One row per reader. An absent row is the neutral state: no inclusion
-- constraint and no exclusion. Tag identifiers are bounded arrays so the
-- canonical Reading List engine stays the only eligibility authority; the
-- arrays are only candidate constraints applied to its eligible frontiers.
-- The CHECK constraints keep a corrupted writer from making the Roll read
-- unbounded and the mode checker rejects anything but ANY/ALL.
CREATE TABLE public.roll_tag_filters (
    user_id integer NOT NULL,
    include_mode character varying(3) DEFAULT 'any'::character varying NOT NULL,
    include_tag_ids integer[] DEFAULT '{}'::integer[] NOT NULL,
    exclude_tag_ids integer[] DEFAULT '{}'::integer[] NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT roll_tag_filters_pkey PRIMARY KEY (user_id),
    CONSTRAINT roll_tag_filters_user_id_fkey
        FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE,
    CONSTRAINT roll_tag_filters_mode_check
        CHECK ((include_mode)::text = ANY (ARRAY['any'::text, 'all'::text])),
    CONSTRAINT roll_tag_filters_include_bound
        CHECK (cardinality(include_tag_ids) <= 100),
    CONSTRAINT roll_tag_filters_exclude_bound
        CHECK (cardinality(exclude_tag_ids) <= 100)
);
