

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
