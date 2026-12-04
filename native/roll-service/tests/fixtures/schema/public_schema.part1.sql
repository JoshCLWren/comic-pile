    created_at timestamp with time zone NOT NULL
);

--
-- Name: events; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.events (
    id integer NOT NULL,
    type character varying(50) NOT NULL,
    "timestamp" timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    die integer,
    result integer,
    selected_thread_id integer,
    selection_method character varying(50),
    rating double precision,
    issues_read integer,
    queue_move character varying(20),
    die_after integer,
    session_id integer,
    thread_id integer,
    issue_id integer,
    issue_number character varying(50),
    recommendation_reason_codes text[],
    source_roll_event_id integer,
    recommendation_context json,
    context json,
    rolling_recommendation_context json,
    user_id integer
);

--
-- Name: external_identities; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.external_identities (
    id integer NOT NULL,
    provider character varying(50) NOT NULL,
    entity_type character varying(20) NOT NULL,
    external_id character varying(100) NOT NULL,
    external_url character varying(500),
    metadata_json json NOT NULL,
    provider_updated_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_external_identity_entity_type CHECK (((entity_type)::text = ANY (ARRAY[('issue'::character varying)::text, ('series'::character varying)::text])))
);

--
-- Name: failed_login_attempts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.failed_login_attempts (
    id integer NOT NULL,
    username character varying(50) NOT NULL,
    ip_address character varying(45) NOT NULL,
    attempted_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: github_issue_submission_limits; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.github_issue_submission_limits (
    user_id integer NOT NULL,
    last_submitted_at timestamp with time zone
);

--
-- Name: issue_duplicate_reconciliations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issue_duplicate_reconciliations (
    id bigint NOT NULL,
    user_id integer NOT NULL,
    canonical_issue_id integer NOT NULL,
    duplicate_issue_ids integer[] NOT NULL,
    preview_token text NOT NULL,
    applied_at timestamp with time zone DEFAULT now() NOT NULL,
    undone_at timestamp with time zone,
    undo_snapshot jsonb,
    details jsonb DEFAULT '{}'::jsonb NOT NULL
);

--
-- Name: issue_external_identity_mappings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issue_external_identity_mappings (
    id integer NOT NULL,
    issue_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    status character varying(20) NOT NULL,
    evidence_source character varying(100),
    confidence double precision,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    rejection_reason character varying(500),
    evidence_json json NOT NULL,
    CONSTRAINT ck_issue_external_identity_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision)))),
    CONSTRAINT ck_issue_external_identity_status CHECK (((status)::text = ANY ((ARRAY['unresolved'::character varying, 'candidate'::character varying, 'confirmed'::character varying, 'rejected'::character varying, 'deferred'::character varying])::text[])))
);

--
-- Name: issue_metadata_corrections; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issue_metadata_corrections (
    id integer NOT NULL,
    issue_id integer NOT NULL,
    field_name character varying(100) NOT NULL,
    provider_value text,
    canonical_value text NOT NULL,
    provenance character varying(100) DEFAULT 'user_correction'::character varying NOT NULL,
    created_by integer NOT NULL,
    reverted_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: issue_read_operation_items; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issue_read_operation_items (
    id bigint NOT NULL,
    operation_id bigint NOT NULL,
    issue_id integer NOT NULL,
    thread_id integer NOT NULL,
    issue_number character varying(50) NOT NULL,
    previous_status character varying(20) NOT NULL,
    previous_read_at timestamp with time zone,
    CONSTRAINT ck_issue_read_operation_items_previous_status CHECK (((previous_status)::text = ANY (ARRAY[('read'::character varying)::text, ('unread'::character varying)::text])))
);

--
-- Name: issue_read_operations; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issue_read_operations (
    id bigint NOT NULL,
    user_id integer NOT NULL,
    operation_type character varying(32) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    undone_at timestamp with time zone,
    applied_event_cursor integer,
    CONSTRAINT ck_issue_read_operations_type CHECK (((operation_type)::text = ANY (ARRAY[('bulk_mark_read'::character varying)::text, ('bulk_mark_unread'::character varying)::text])))
);

--
-- Name: issues; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.issues (
    id integer NOT NULL,
    thread_id integer NOT NULL,
    issue_number character varying(50) NOT NULL,
    status character varying(20) NOT NULL,
    read_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    "position" integer NOT NULL,
    catalog_issue_id bigint,
    merged_into_issue_id integer,
    merged_at timestamp with time zone,
    issue_number_alias character varying(50)
);

--
-- Name: migration_data_deletion_audit; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.migration_data_deletion_audit (
    id integer NOT NULL,
    migration_revision character varying(32) NOT NULL,
    resource character varying(100) NOT NULL,
    row_count bigint NOT NULL,
    recorded_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: password_reset_tokens; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.password_reset_tokens (
    id integer NOT NULL,
    user_id integer NOT NULL,
    token_digest character varying(64) NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    used_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: perf_alarm_counters; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.perf_alarm_counters (
    fingerprint character varying(32) NOT NULL,
    utc_day date NOT NULL,
    hit_count integer NOT NULL
);

--
-- Name: perf_alarm_incidents; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.perf_alarm_incidents (
    fingerprint character varying(32) NOT NULL,
    open_issue_number integer,
    last_closed_issue_number integer,
    last_comment_at timestamp with time zone,
    filing_claimed_at timestamp with time zone
);

--
-- Name: performance_metrics; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.performance_metrics (
    id integer NOT NULL,
    "timestamp" timestamp with time zone DEFAULT now() NOT NULL,
    deployment_id character varying(255),
    request_path character varying(500),
    metric_type character varying(100) NOT NULL,
    cold boolean NOT NULL,
    response_time_ms double precision NOT NULL,
    success boolean DEFAULT true NOT NULL,
    user_id integer
);

--
-- Name: queue_exclusion_groups; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.queue_exclusion_groups (
    id integer NOT NULL,
    user_id integer NOT NULL,
    source_kind character varying(32) NOT NULL,
    source_id integer NOT NULL,
    source_name character varying(500) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_queue_exclusion_groups_source_kind CHECK (((source_kind)::text = ANY (ARRAY[('reading_list'::character varying)::text, ('reading_plan'::character varying)::text, ('crossover'::character varying)::text])))
);

--
-- Name: reading_order_items; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_order_items (
    id integer NOT NULL,
    reading_order_id integer NOT NULL,
    thread_id integer NOT NULL,
    "position" integer NOT NULL,
    issue_number character varying(50)
);

--
-- Name: reading_orders; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_orders (
    id integer NOT NULL,
    name character varying(200) NOT NULL,
    description text,
    user_id integer NOT NULL
);

--
-- Name: reading_plan_dependencies; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_plan_dependencies (
    plan_id integer NOT NULL,
    dependency_id integer NOT NULL,
    explanation character varying(500)
);

--
-- Name: reading_plan_issues; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_plan_issues (
    plan_id integer NOT NULL,
    occurrence_id character varying(80) NOT NULL,
    issue_id integer NOT NULL,
    lane_id character varying(80) NOT NULL,
    display_position integer NOT NULL,
    label character varying(200),
    reader_role character varying(32),
    reader_optional boolean,
    is_checkpoint boolean DEFAULT false NOT NULL,
    source_metadata_json json
);

--
-- Name: reading_plan_release_sources; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_plan_release_sources (
    id integer NOT NULL,
    plan_id integer NOT NULL,
    thread_id integer NOT NULL,
    external_identity_id integer NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    last_synced_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    custom_cbl_list_id integer
);

--
-- Name: reading_plan_source_placements; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_plan_source_placements (
    id integer NOT NULL,
    plan_id integer NOT NULL,
    occurrence_id character varying(80) NOT NULL,
    plan_source_id integer NOT NULL,
    source_position integer
);

--
-- Name: reading_plan_sources; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reading_plan_sources (
    id integer NOT NULL,
    plan_id integer NOT NULL,
    raw_source_path character varying(1000) NOT NULL,
    repository character varying(255),
    source_path character varying(1000),
    revision_sha character varying(64),
    content_hash character varying(64),
    cbl_source_list_id integer,
    custom_cbl_list_id integer,
    adopted_at timestamp with time zone,
    recorded_at timestamp with time zone NOT NULL,
    metadata_json json
);

--
-- Name: recommendation_contexts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.recommendation_contexts (
    id integer NOT NULL,
    event_id integer NOT NULL,
    schema_version integer DEFAULT 1 NOT NULL,
    created_at timestamp with time zone NOT NULL,
    intent character varying(30) NOT NULL,
    intent_source character varying(30) NOT NULL,
    intent_confidence double precision DEFAULT '0'::double precision NOT NULL,
    bandwidth character varying(30),
    bandwidth_source character varying(30),
    bandwidth_confidence double precision,
    candidate_factors json,
    final_weight double precision,
    random_bypass boolean DEFAULT false NOT NULL,
    balanced_neutrality boolean DEFAULT false NOT NULL,
    effort_minutes double precision,
    effort_band character varying(20),
    effort_source character varying(30),
    effort_confidence double precision,
    effort_sample_count integer
);

--
-- Name: releases; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.releases (
    id integer NOT NULL,
    source_repository character varying(255) NOT NULL,
    source_pr_number integer,
    source_merge_sha character varying(64),
    merged_at timestamp with time zone,
    released_at timestamp with time zone NOT NULL,
    category character varying(100) NOT NULL,
    title character varying(255) NOT NULL,
    summary text NOT NULL,
    body text,
    visibility character varying(20) NOT NULL,
    status character varying(20) NOT NULL,
    sort_order integer NOT NULL,
    provenance_json json NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_release_status CHECK (((status)::text = ANY (ARRAY[('draft'::character varying)::text, ('published'::character varying)::text, ('retracted'::character varying)::text]))),
    CONSTRAINT ck_release_visibility CHECK (((visibility)::text = ANY (ARRAY[('public'::character varying)::text, ('internal'::character varying)::text])))
);

--
-- Name: revoked_tokens; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.revoked_tokens (
    id integer NOT NULL,
    user_id integer NOT NULL,
    jti character varying(64) NOT NULL,
    revoked_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    expires_at timestamp with time zone NOT NULL
);

--
-- Name: sessions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.sessions (
    id integer NOT NULL,
    started_at timestamp with time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    ended_at timestamp with time zone,
    start_die integer NOT NULL,
    user_id integer NOT NULL,
    pending_thread_updated_at timestamp with time zone,
    pending_thread_id integer,
    manual_die integer,
    snoozed_thread_ids json,
    pending_issue_id integer,
    predicted_bandwidth character varying(20),
    active_bandwidth character varying(20),
    bandwidth_confidence double precision,
    bandwidth_source character varying(30),
    bandwidth_version character varying(50),
    reading_bandwidth character varying(16),
    reading_intent character varying(16),
    reading_mode_source character varying(16),
    reading_mode_suggested boolean DEFAULT false NOT NULL,
    active_intent character varying(30),
    predicted_intent character varying(30),
    intent_confidence double precision,
    intent_source character varying(30),
    intent_version character varying(50),
    session_mode_correction_guidance json,
    timezone character varying(100),
    bandwidth_updated_at timestamp with time zone,
    skipped_thread_ids json,
    CONSTRAINT ck_sessions_active_bandwidth_valid CHECK (((active_bandwidth IS NULL) OR ((active_bandwidth)::text = ANY (ARRAY[('light'::character varying)::text, ('balanced'::character varying)::text, ('deep'::character varying)::text])))),
    CONSTRAINT ck_sessions_active_intent_valid CHECK (((active_intent IS NULL) OR ((active_intent)::text = ANY (ARRAY[('balanced'::character varying)::text, ('momentum'::character varying)::text, ('familiar'::character varying)::text, ('explore'::character varying)::text, ('random'::character varying)::text])))),
    CONSTRAINT ck_sessions_bandwidth_confidence_range CHECK (((bandwidth_confidence IS NULL) OR ((bandwidth_confidence >= (0)::double precision) AND (bandwidth_confidence <= (1)::double precision)))),
    CONSTRAINT ck_sessions_bandwidth_source_valid CHECK (((bandwidth_source IS NULL) OR ((bandwidth_source)::text = ANY (ARRAY[('inferred'::character varying)::text, ('manual'::character varying)::text, ('snooze'::character varying)::text, ('quiz'::character varying)::text])))),
    CONSTRAINT ck_sessions_intent_confidence_range CHECK (((intent_confidence IS NULL) OR ((intent_confidence >= (0)::double precision) AND (intent_confidence <= (1)::double precision)))),
    CONSTRAINT ck_sessions_intent_source_valid CHECK (((intent_source IS NULL) OR ((intent_source)::text = ANY (ARRAY[('inferred'::character varying)::text, ('manual'::character varying)::text, ('snooze'::character varying)::text, ('quiz'::character varying)::text])))),
    CONSTRAINT ck_sessions_predicted_bandwidth_valid CHECK (((predicted_bandwidth IS NULL) OR ((predicted_bandwidth)::text = ANY (ARRAY[('light'::character varying)::text, ('balanced'::character varying)::text, ('deep'::character varying)::text])))),
    CONSTRAINT ck_sessions_predicted_intent_valid CHECK (((predicted_intent IS NULL) OR ((predicted_intent)::text = ANY (ARRAY[('balanced'::character varying)::text, ('momentum'::character varying)::text, ('familiar'::character varying)::text, ('explore'::character varying)::text, ('random'::character varying)::text]))))
);

--
-- Name: snapshots; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.snapshots (
    id integer NOT NULL,
    session_id integer NOT NULL,
    event_id integer,
    thread_states json NOT NULL,
    created_at timestamp with time zone NOT NULL,
    description text,
    session_state json,
    snapshot_kind character varying(20),
    schema_version integer
);

--
-- Name: tag_assignments; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.tag_assignments (
    id integer NOT NULL,
    tag_id integer NOT NULL,
    target_type character varying(50) NOT NULL,
    target_id integer NOT NULL,
    created_at timestamp with time zone NOT NULL
);

--
-- Name: tags; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.tags (
    id integer NOT NULL,
    name character varying(100) NOT NULL,
    normalized_name character varying(100) NOT NULL,
    scope character varying(10) NOT NULL,
    owner_user_id integer,
    color character varying(7) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: taste_signals; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.taste_signals (
    id integer NOT NULL,
    user_id integer NOT NULL,
    signal_type character varying(20) NOT NULL,
    external_key character varying(255) NOT NULL,
    display_name character varying(200) NOT NULL,
