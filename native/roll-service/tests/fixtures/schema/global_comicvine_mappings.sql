--
-- Name: TABLE comicvine_canonical_aliases; Type: COMMENT; Schema: public; Owner: -
--

COMMENT ON TABLE public.comicvine_canonical_aliases IS '#6201 edition-aware local references resolved to canonical ComicVine identities';

--
-- Name: TABLE comicvine_global_mappings; Type: COMMENT; Schema: public; Owner: -
--

COMMENT ON TABLE public.comicvine_global_mappings IS '#6201 global ComicVine canonical mapping authority (no user ownership)';

--
-- Name: TABLE comicvine_mapping_conflicts; Type: COMMENT; Schema: public; Owner: -
--

COMMENT ON TABLE public.comicvine_mapping_conflicts IS '#6201 retained evidence for ambiguous or conflicting mapping decisions';

--
-- Name: comicvine_canonical_aliases comicvine_canonical_aliases_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_canonical_aliases
    ADD CONSTRAINT comicvine_canonical_aliases_pkey PRIMARY KEY (id);

--
-- Name: comicvine_canonical_aliases uq_comicvine_canonical_alias; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_canonical_aliases
    ADD CONSTRAINT uq_comicvine_canonical_alias UNIQUE (scope, alias_key);

--
-- Name: comicvine_global_corrections comicvine_global_corrections_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_corrections
    ADD CONSTRAINT comicvine_global_corrections_pkey PRIMARY KEY (id);

--
-- Name: comicvine_global_corrections uq_comicvine_global_correction; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_corrections
    ADD CONSTRAINT uq_comicvine_global_correction UNIQUE (external_identity_id, field_name);

--
-- Name: comicvine_global_mappings comicvine_global_mappings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_mappings
    ADD CONSTRAINT comicvine_global_mappings_pkey PRIMARY KEY (id);

--
-- Name: comicvine_global_mappings uq_comicvine_global_mapping; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_mappings
    ADD CONSTRAINT uq_comicvine_global_mapping UNIQUE (scope, canonical_key);

--
-- Name: comicvine_mapping_conflicts comicvine_mapping_conflicts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_mapping_conflicts
    ADD CONSTRAINT comicvine_mapping_conflicts_pkey PRIMARY KEY (id);

--
-- Name: comicvine_mapping_conflicts uq_comicvine_mapping_conflict; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_mapping_conflicts
    ADD CONSTRAINT uq_comicvine_mapping_conflict UNIQUE (scope, alias_key, reason);

--
-- Name: comicvine_canonical_aliases id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_canonical_aliases ALTER COLUMN id SET DEFAULT nextval('public.comicvine_canonical_aliases_id_seq'::regclass);

--
-- Name: comicvine_global_corrections id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_corrections ALTER COLUMN id SET DEFAULT nextval('public.comicvine_global_corrections_id_seq'::regclass);

--
-- Name: comicvine_global_mappings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_mappings ALTER COLUMN id SET DEFAULT nextval('public.comicvine_global_mappings_id_seq'::regclass);

--
-- Name: comicvine_mapping_conflicts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_mapping_conflicts ALTER COLUMN id SET DEFAULT nextval('public.comicvine_mapping_conflicts_id_seq'::regclass);

--
-- Name: comicvine_canonical_aliases fk_comicvine_canonical_alias_mapping; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_canonical_aliases
    ADD CONSTRAINT fk_comicvine_canonical_alias_mapping FOREIGN KEY (scope, canonical_key) REFERENCES public.comicvine_global_mappings(scope, canonical_key) ON DELETE RESTRICT;

--
-- Name: comicvine_global_corrections fk_comicvine_global_correction_identity; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_corrections
    ADD CONSTRAINT fk_comicvine_global_correction_identity FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: comicvine_global_mappings fk_comicvine_global_mapping_identity; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.comicvine_global_mappings
    ADD CONSTRAINT fk_comicvine_global_mapping_identity FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: refresh_comicvine_global_mappings(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.refresh_comicvine_global_mappings() RETURNS void
    LANGUAGE plpgsql
    AS $$
BEGIN
-- ---------------------------------------------------------------------------
-- Canonical identities: one row per provider-native comic identity that any
-- confirmed local mapping already uses. ComicVine volume and issue ids are
-- edition-aware by construction, so distinct editions stay distinct.
-- ---------------------------------------------------------------------------

INSERT INTO public.comicvine_global_mappings
    (scope, canonical_key, external_identity_id, authority, provenance_json)
SELECT 'series', 'comicvine:series:' || e.external_id, e.id,
       CASE WHEN bool_or(t.user_id = 1) THEN 'owner_user_1' ELSE 'user_confirmed' END,
       jsonb_build_object(
           'entity_type', 'series',
           'confirmed_users', (SELECT jsonb_agg(DISTINCT t2.user_id ORDER BY t2.user_id)
                               FROM public.thread_external_series_mappings m2
                               JOIN public.threads t2 ON t2.id = m2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.thread_external_series_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE SET authority = CASE
    WHEN EXCLUDED.authority = 'owner_user_1' THEN 'owner_user_1'
    WHEN public.comicvine_global_mappings.authority = 'trusted_correction' THEN 'trusted_correction'
    ELSE EXCLUDED.authority END,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

INSERT INTO public.comicvine_global_mappings
    (scope, canonical_key, external_identity_id, authority, provenance_json)
SELECT 'issue', 'comicvine:issue:' || e.external_id, e.id,
       CASE WHEN bool_or(t.user_id = 1) THEN 'owner_user_1' ELSE 'user_confirmed' END,
       jsonb_build_object(
           'entity_type', 'issue',
           'confirmed_users', (SELECT jsonb_agg(DISTINCT t2.user_id ORDER BY t2.user_id)
                               FROM public.issue_external_identity_mappings m2
                               JOIN public.issues i2 ON i2.id = m2.issue_id
                               JOIN public.threads t2 ON t2.id = i2.thread_id
                               WHERE m2.external_identity_id = e.id AND m2.status = 'confirmed'))
FROM public.external_identities e
JOIN public.issue_external_identity_mappings m ON m.external_identity_id = e.id AND m.status = 'confirmed'
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue'
GROUP BY e.id, e.external_id
ON CONFLICT (scope, canonical_key) DO UPDATE SET authority = CASE
    WHEN EXCLUDED.authority = 'owner_user_1' THEN 'owner_user_1'
    WHEN public.comicvine_global_mappings.authority = 'trusted_correction' THEN 'trusted_correction'
    ELSE EXCLUDED.authority END,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

-- ---------------------------------------------------------------------------
-- Evidence and deterministic conflict resolution. Only confirmed mappings
-- compete. User 1's single confirmed identity wins regardless of insertion
-- order; nonconfirmed user-1 evidence never displaces a confirmed mapping;
-- conflicting user-1 evidence (or competing other-user confirmations with no
-- user-1 decision) is retained as an unresolved conflict and mints no alias.
-- ---------------------------------------------------------------------------

CREATE TEMP TABLE comicvine_mapping_evidence ON COMMIT DROP AS
SELECT 'series'::character varying(10) AS scope,
       lower(btrim(COALESCE(NULLIF(e.metadata_json ->> 'name', ''), t.title))) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                          e.metadata_json ->> 'start_year',
                          e.metadata_json -> 'volume' ->> 'start_year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json ->> 'publisher',
                                   e.metadata_json -> 'publisher' ->> 'name', '')) AS alias_key,
       e.external_id, t.user_id, m.status,
       (lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                       e.metadata_json ->> 'start_year',
                       e.metadata_json -> 'volume' ->> 'start_year', '')) <> ''
        AND lower(COALESCE(e.metadata_json ->> 'publisher',
                           e.metadata_json -> 'publisher' ->> 'name', '')) <> '') AS has_edition
FROM public.thread_external_series_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.threads t ON t.id = m.thread_id
WHERE e.provider = 'comicvine' AND e.entity_type = 'series'
UNION ALL
SELECT 'issue'::character varying(10),
       lower(btrim(t.title)) || '|v=' ||
           lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                          e.metadata_json ->> 'start_year',
                          e.metadata_json -> 'volume' ->> 'start_year',
                          sm.metadata_json ->> 'volume_year', sm.metadata_json ->> 'year',
                          sm.metadata_json ->> 'start_year',
                          sm.metadata_json -> 'volume' ->> 'start_year', '')) ||
           '|p=' || lower(COALESCE(e.metadata_json ->> 'publisher',
                                   e.metadata_json -> 'publisher' ->> 'name',
                                   sm.metadata_json ->> 'publisher',
                                   sm.metadata_json -> 'publisher' ->> 'name', '')) ||
           '|i=' || lower(btrim(COALESCE(i.issue_number, '1'))),
       e.external_id, t.user_id, m.status,
       (lower(COALESCE(e.metadata_json ->> 'volume_year', e.metadata_json ->> 'year',
                       e.metadata_json ->> 'start_year',
                       e.metadata_json -> 'volume' ->> 'start_year',
                       sm.metadata_json ->> 'volume_year', sm.metadata_json ->> 'year',
                       sm.metadata_json ->> 'start_year',
                       sm.metadata_json -> 'volume' ->> 'start_year', '')) <> ''
        AND lower(COALESCE(e.metadata_json ->> 'publisher',
                           e.metadata_json -> 'publisher' ->> 'name',
                           sm.metadata_json ->> 'publisher',
                           sm.metadata_json -> 'publisher' ->> 'name', '')) <> '')
FROM public.issue_external_identity_mappings m
JOIN public.external_identities e ON e.id = m.external_identity_id
JOIN public.issues i ON i.id = m.issue_id
JOIN public.threads t ON t.id = i.thread_id
LEFT JOIN LATERAL (
    SELECT se.metadata_json
    FROM public.thread_external_series_mappings sm2
    JOIN public.external_identities se ON se.id = sm2.external_identity_id
    WHERE sm2.thread_id = i.thread_id AND sm2.status = 'confirmed'
    ORDER BY sm2.id LIMIT 1
) sm ON true
WHERE e.provider = 'comicvine' AND e.entity_type = 'issue';

CREATE TEMP TABLE comicvine_mapping_decisions ON COMMIT DROP AS
SELECT scope, alias_key,
       count(DISTINCT CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_confirmed_ids,
       count(DISTINCT CASE WHEN status = 'confirmed' THEN external_id END) AS confirmed_ids,
       min(CASE WHEN user_id = 1 AND status = 'confirmed' THEN external_id END) AS user1_choice,
       min(CASE WHEN status = 'confirmed' THEN external_id END) AS any_choice,
       bool_or(has_edition) AS has_edition,
       jsonb_agg(jsonb_build_object('user_id', user_id, 'external_id', external_id, 'status', status)
                 ORDER BY user_id, external_id, status) AS evidence
FROM comicvine_mapping_evidence
GROUP BY scope, alias_key;

-- A repeatable backfill must converge with a fresh migration: replace the
-- aliases and conflicts *this function* derived on the previous run, keeping
-- runtime-written evidence (which has neither decision marker). Without this
-- a later user-1 confirmation would leave stale canonical keys and resolutions
-- in place, so pre/post reconciliation could not compare exact decisions.
DELETE FROM public.comicvine_canonical_aliases
WHERE provenance_json ? 'resolved_by';
DELETE FROM public.comicvine_mapping_conflicts
WHERE evidence_json ? 'user1_confirmed_ids';

INSERT INTO public.comicvine_mapping_conflicts
    (scope, alias_key, reason, resolution, resolved_canonical_key, evidence_json)
SELECT scope, alias_key,
       CASE WHEN user1_confirmed_ids > 1 THEN 'user1_conflicting_confirmed'
            ELSE 'conflicting_confirmations' END,
       -- A conflict with no chosen canonical key is still unresolved: never
       -- label it 'other_user_confirmed' when chosen IS NULL, or the coverage
       -- view hides a genuine multi-conflict from reconciliation.
       CASE WHEN user1_confirmed_ids > 1 THEN 'unresolved'
            WHEN user1_confirmed_ids = 1 AND chosen IS NOT NULL THEN 'user_1_authoritative'
            WHEN chosen IS NOT NULL THEN 'other_user_confirmed'
            ELSE 'unresolved' END,
       CASE WHEN chosen IS NOT NULL
            THEN (CASE WHEN scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || chosen
            ELSE NULL END,
       jsonb_build_object('evidence', evidence, 'user1_confirmed_ids', user1_confirmed_ids,
                          'confirmed_ids', confirmed_ids, 'chosen_external_id', chosen)
FROM (
    SELECT d.*,
           CASE WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
                WHEN d.user1_confirmed_ids > 1 THEN NULL
                WHEN d.confirmed_ids = 1 THEN d.any_choice
                ELSE NULL END AS chosen
    FROM comicvine_mapping_decisions d
) resolved
WHERE confirmed_ids > 1
ON CONFLICT (scope, alias_key, reason) DO UPDATE
    resolved_canonical_key = EXCLUDED.resolved_canonical_key,
    evidence_json = EXCLUDED.evidence_json,
    updated_at = now();

INSERT INTO public.comicvine_canonical_aliases
    (scope, alias_key, canonical_key, provenance_json)
SELECT scope, alias_key,
       (CASE WHEN scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || chosen,
       jsonb_build_object('evidence', evidence, 'resolved_by',
                          CASE WHEN user1_confirmed_ids = 1 THEN 'user_1_authoritative' ELSE 'other_user_confirmed' END)
FROM (
    SELECT d.*,
           CASE WHEN d.user1_confirmed_ids = 1 THEN d.user1_choice
                WHEN d.user1_confirmed_ids > 1 THEN NULL
                WHEN d.confirmed_ids = 1 THEN d.any_choice
                ELSE NULL END AS chosen
    FROM comicvine_mapping_decisions d
) resolved
WHERE chosen IS NOT NULL
  AND resolved.has_edition
  AND EXISTS (SELECT 1 FROM public.comicvine_global_mappings g
              WHERE g.scope = resolved.scope AND g.canonical_key =
                    (CASE WHEN resolved.scope = 'series' THEN 'comicvine:series:' ELSE 'comicvine:issue:' END) || resolved.chosen)
ON CONFLICT (scope, alias_key) DO UPDATE SET
    canonical_key = EXCLUDED.canonical_key,
    provenance_json = EXCLUDED.provenance_json, updated_at = now();

DROP TABLE comicvine_mapping_decisions;
DROP TABLE comicvine_mapping_evidence;
END;
$$;

--
-- Name: comicvine_canonical_aliases_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_canonical_aliases_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_global_corrections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_global_corrections_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_global_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_global_mappings_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_mapping_conflicts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.comicvine_mapping_conflicts_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: comicvine_canonical_aliases_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.comicvine_canonical_aliases_id_seq OWNED BY public.comicvine_canonical_aliases.id;

--
-- Name: comicvine_global_corrections_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.comicvine_global_corrections_id_seq OWNED BY public.comicvine_global_corrections.id;

--
-- Name: comicvine_global_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.comicvine_global_mappings_id_seq OWNED BY public.comicvine_global_mappings.id;

--
-- Name: comicvine_mapping_conflicts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.comicvine_mapping_conflicts_id_seq OWNED BY public.comicvine_mapping_conflicts.id;

--
-- Name: comicvine_canonical_aliases; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.comicvine_canonical_aliases (
    id bigint NOT NULL,
    scope character varying(10) NOT NULL,
    alias_key character varying(300) NOT NULL,
    canonical_key character varying(200) NOT NULL,
    status character varying(20) DEFAULT 'confirmed'::character varying NOT NULL,
    provenance_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_comicvine_canonical_alias_scope CHECK (((scope)::text = ANY (ARRAY[('issue'::character varying)::text, ('series'::character varying)::text])))
);

--
-- Name: comicvine_global_corrections; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.comicvine_global_corrections (
    id bigint NOT NULL,
    external_identity_id integer NOT NULL,
    field_name character varying(100) NOT NULL,
    canonical_value text NOT NULL,
    updated_by integer NOT NULL,
    reverted_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: comicvine_global_mappings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.comicvine_global_mappings (
    id bigint NOT NULL,
    scope character varying(10) NOT NULL,
    canonical_key character varying(200) NOT NULL,
    external_identity_id integer NOT NULL,
    status character varying(20) DEFAULT 'confirmed'::character varying NOT NULL,
    authority character varying(40) DEFAULT 'user_confirmed'::character varying NOT NULL,
    provenance_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_comicvine_global_mapping_scope CHECK (((scope)::text = ANY (ARRAY[('issue'::character varying)::text, ('series'::character varying)::text]))),
    CONSTRAINT ck_comicvine_global_mapping_status CHECK (((status)::text = ANY (ARRAY[('confirmed'::character varying)::text, ('candidate'::character varying)::text, ('rejected'::character varying)::text])))
);

--
-- Name: comicvine_mapping_conflicts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.comicvine_mapping_conflicts (
    id bigint NOT NULL,
    scope character varying(10) NOT NULL,
    alias_key character varying(300) NOT NULL,
    reason character varying(60) NOT NULL,
    resolution character varying(30) DEFAULT 'unresolved'::character varying NOT NULL,
    resolved_canonical_key character varying(200),
    evidence_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_comicvine_mapping_conflict_resolution CHECK (((resolution)::text = ANY (ARRAY[('unresolved'::character varying)::text, ('user_1_authoritative'::character varying)::text, ('other_user_confirmed'::character varying)::text]))),
    CONSTRAINT ck_comicvine_mapping_conflict_scope CHECK (((scope)::text = ANY (ARRAY[('issue'::character varying)::text, ('series'::character varying)::text])))
);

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
