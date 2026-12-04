    affinity_estimate double precision,
    evidence_count integer DEFAULT 0 NOT NULL,
    distinct_thread_count integer DEFAULT 0 NOT NULL,
    confidence double precision,
    user_verdict character varying(20),
    verdict_at timestamp with time zone,
    first_observed_at timestamp with time zone,
    last_observed_at timestamp with time zone,
    last_prompted_at timestamp with time zone,
    prompt_suppressed_until timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_taste_signal_affinity_range CHECK (((affinity_estimate IS NULL) OR ((affinity_estimate >= ('-1'::integer)::double precision) AND (affinity_estimate <= (1)::double precision)))),
    CONSTRAINT ck_taste_signal_confidence_range CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision)))),
    CONSTRAINT ck_taste_signal_evidence_non_negative CHECK (((evidence_count >= 0) AND (distinct_thread_count >= 0))),
    CONSTRAINT ck_taste_signal_signal_type CHECK (((signal_type)::text = ANY (ARRAY[('creator'::character varying)::text, ('character'::character varying)::text, ('team'::character varying)::text, ('publisher'::character varying)::text, ('era'::character varying)::text]))),
    CONSTRAINT ck_taste_signal_user_verdict CHECK (((user_verdict IS NULL) OR ((user_verdict)::text = ANY (ARRAY[('confirmed'::character varying)::text, ('sometimes'::character varying)::text, ('rejected'::character varying)::text]))))
);

--
-- Name: thread_external_series_mappings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.thread_external_series_mappings (
    id integer NOT NULL,
    thread_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    status character varying(20) NOT NULL,
    evidence_source character varying(100),
    confidence double precision,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_thread_external_series_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision)))),
    CONSTRAINT ck_thread_external_series_status CHECK (((status)::text = ANY ((ARRAY['unresolved'::character varying, 'candidate'::character varying, 'confirmed'::character varying, 'rejected'::character varying, 'deferred'::character varying])::text[])))
);

--
-- Name: threads; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.threads (
    id integer NOT NULL,
    title character varying(200) NOT NULL,
    format character varying(50) DEFAULT 'Comic'::character varying,
    issues_remaining integer NOT NULL,
    queue_position integer NOT NULL,
    status character varying(20) NOT NULL,
    last_rating double precision,
    last_activity_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    user_id integer NOT NULL,
    notes text,
    is_blocked boolean DEFAULT false NOT NULL,
    is_test boolean DEFAULT false NOT NULL,
    total_issues integer,
    next_unread_issue_id integer,
    reading_progress character varying(20),
    manual_creator_credits json DEFAULT '[]'::json NOT NULL,
    catalog_series_id bigint,
    queue_order_key bigint,
    queue_position_is_manual boolean DEFAULT false NOT NULL,
    queue_exclusion_group_id integer
);

--
-- Name: user_preferences; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.user_preferences (
    id integer NOT NULL,
    user_id integer NOT NULL,
    theme character varying(50) DEFAULT 'classic'::character varying NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: users; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.users (
    id integer NOT NULL,
    username character varying(50) NOT NULL,
    created_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    email character varying(255),
    password_hash character varying(255),
    is_admin boolean DEFAULT false NOT NULL,
    password_changed_at timestamp with time zone
);

--
-- Name: events trg_assign_event_owner; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER trg_assign_event_owner BEFORE INSERT OR UPDATE OF user_id, session_id, thread_id, issue_id, selected_thread_id, source_roll_event_id ON public.events FOR EACH ROW EXECUTE FUNCTION public.assign_event_owner();

--
-- Name: comicvine_global_mapping_coverage; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.comicvine_global_mapping_coverage AS
 SELECT scope,
    count(*) AS canonical_mappings,
    count(*) FILTER (WHERE ((authority)::text = 'owner_user_1'::text)) AS user1_authoritative,
    ( SELECT count(*) AS count
           FROM public.comicvine_canonical_aliases a
          WHERE ((a.scope)::text = (m.scope)::text)) AS aliases,
    ( SELECT count(*) AS count
           FROM public.comicvine_mapping_conflicts c
          WHERE (((c.scope)::text = (m.scope)::text) AND ((c.resolution)::text = 'unresolved'::text))) AS unresolved_conflicts,
    jsonb_agg(DISTINCT canonical_key ORDER BY canonical_key) AS canonical_keys
   FROM public.comicvine_global_mappings m
  GROUP BY scope;
