CREATE SEQUENCE public.issues_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: migration_data_deletion_audit_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.migration_data_deletion_audit_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: password_reset_tokens_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.password_reset_tokens_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: performance_metrics_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.performance_metrics_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: queue_exclusion_groups_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.queue_exclusion_groups_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: reading_order_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reading_order_items_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: reading_orders_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reading_orders_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: reading_plan_release_sources_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reading_plan_release_sources_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: reading_plan_source_placements_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reading_plan_source_placements_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: reading_plan_sources_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reading_plan_sources_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: recommendation_contexts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.recommendation_contexts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: releases_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.releases_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: revoked_tokens_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.revoked_tokens_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: sessions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.sessions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: snapshots_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.snapshots_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: tag_assignments_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.tag_assignments_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: tags_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.tags_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: taste_signals_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.taste_signals_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: thread_external_series_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.thread_external_series_mappings_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: threads_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.threads_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: user_preferences_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.user_preferences_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: users_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.users_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: catalog_commit_receipts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.catalog_commit_receipts_id_seq OWNED BY public.catalog_commit_receipts.id;

--
-- Name: catalog_issues_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.catalog_issues_id_seq OWNED BY public.catalog_issues.id;

--
-- Name: catalog_series_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.catalog_series_id_seq OWNED BY public.catalog_series.id;

--
-- Name: cbl_adoption_receipts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.cbl_adoption_receipts_id_seq OWNED BY public.cbl_adoption_receipts.id;

--
-- Name: cbl_source_entries_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.cbl_source_entries_id_seq OWNED BY public.cbl_source_entries.id;

--
-- Name: cbl_source_lists_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.cbl_source_lists_id_seq OWNED BY public.cbl_source_lists.id;

--
-- Name: cbl_sources_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.cbl_sources_id_seq OWNED BY public.cbl_sources.id;

--
-- Name: collection_exclusions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.collection_exclusions_id_seq OWNED BY public.collection_exclusions.id;

--
-- Name: comicvine_canonical_aliases_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

--
-- Name: comicvine_global_corrections_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

--
-- Name: comicvine_global_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

--
-- Name: comicvine_mapping_conflicts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

--
-- Name: continuity_plans_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.continuity_plans_id_seq OWNED BY public.continuity_plans.id;

--
-- Name: continuity_rule_selected_members_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.continuity_rule_selected_members_id_seq OWNED BY public.continuity_rule_selected_members.id;

--
-- Name: continuity_rules_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.continuity_rules_id_seq OWNED BY public.continuity_rules.id;

--
-- Name: custom_cbl_entries_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.custom_cbl_entries_id_seq OWNED BY public.custom_cbl_entries.id;

--
-- Name: custom_cbl_lists_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.custom_cbl_lists_id_seq OWNED BY public.custom_cbl_lists.id;

--
-- Name: custom_cbl_overlap_decisions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.custom_cbl_overlap_decisions_id_seq OWNED BY public.custom_cbl_overlap_decisions.id;

--
-- Name: custom_cbl_replacement_snapshots_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.custom_cbl_replacement_snapshots_id_seq OWNED BY public.custom_cbl_replacement_snapshots.id;

--
-- Name: custom_cbl_source_links_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.custom_cbl_source_links_id_seq OWNED BY public.custom_cbl_source_links.id;

--
-- Name: delivery_records_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.delivery_records_id_seq OWNED BY public.delivery_records.id;

--
-- Name: dependencies_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.dependencies_id_seq OWNED BY public.dependencies.id;

--
-- Name: dependency_group_memberships_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.dependency_group_memberships_id_seq OWNED BY public.dependency_group_memberships.id;

--
-- Name: dependency_groups_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.dependency_groups_id_seq OWNED BY public.dependency_groups.id;

--
-- Name: events_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.events_id_seq OWNED BY public.events.id;

--
-- Name: external_identities_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.external_identities_id_seq OWNED BY public.external_identities.id;

--
-- Name: failed_login_attempts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.failed_login_attempts_id_seq OWNED BY public.failed_login_attempts.id;

--
-- Name: issue_duplicate_reconciliations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issue_duplicate_reconciliations_id_seq OWNED BY public.issue_duplicate_reconciliations.id;

--
-- Name: issue_external_identity_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issue_external_identity_mappings_id_seq OWNED BY public.issue_external_identity_mappings.id;

--
-- Name: issue_metadata_corrections_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issue_metadata_corrections_id_seq OWNED BY public.issue_metadata_corrections.id;

--
-- Name: issue_read_operation_items_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issue_read_operation_items_id_seq OWNED BY public.issue_read_operation_items.id;

--
-- Name: issue_read_operations_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issue_read_operations_id_seq OWNED BY public.issue_read_operations.id;

--
-- Name: issues_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.issues_id_seq OWNED BY public.issues.id;

--
-- Name: migration_data_deletion_audit_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.migration_data_deletion_audit_id_seq OWNED BY public.migration_data_deletion_audit.id;

--
-- Name: password_reset_tokens_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.password_reset_tokens_id_seq OWNED BY public.password_reset_tokens.id;

--
-- Name: performance_metrics_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.performance_metrics_id_seq OWNED BY public.performance_metrics.id;

--
-- Name: queue_exclusion_groups_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.queue_exclusion_groups_id_seq OWNED BY public.queue_exclusion_groups.id;

--
-- Name: reading_order_items_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reading_order_items_id_seq OWNED BY public.reading_order_items.id;

--
-- Name: reading_orders_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reading_orders_id_seq OWNED BY public.reading_orders.id;

--
-- Name: reading_plan_release_sources_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reading_plan_release_sources_id_seq OWNED BY public.reading_plan_release_sources.id;

--
-- Name: reading_plan_source_placements_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reading_plan_source_placements_id_seq OWNED BY public.reading_plan_source_placements.id;

--
-- Name: reading_plan_sources_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reading_plan_sources_id_seq OWNED BY public.reading_plan_sources.id;

--
-- Name: recommendation_contexts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.recommendation_contexts_id_seq OWNED BY public.recommendation_contexts.id;

--
-- Name: releases_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.releases_id_seq OWNED BY public.releases.id;

--
-- Name: revoked_tokens_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.revoked_tokens_id_seq OWNED BY public.revoked_tokens.id;

--
-- Name: sessions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.sessions_id_seq OWNED BY public.sessions.id;

--
-- Name: snapshots_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.snapshots_id_seq OWNED BY public.snapshots.id;

--
-- Name: tag_assignments_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.tag_assignments_id_seq OWNED BY public.tag_assignments.id;

--
-- Name: tags_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.tags_id_seq OWNED BY public.tags.id;

--
-- Name: taste_signals_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.taste_signals_id_seq OWNED BY public.taste_signals.id;

--
-- Name: thread_external_series_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.thread_external_series_mappings_id_seq OWNED BY public.thread_external_series_mappings.id;

--
-- Name: threads_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.threads_id_seq OWNED BY public.threads.id;

--
-- Name: user_preferences_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.user_preferences_id_seq OWNED BY public.user_preferences.id;

--
-- Name: users_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.users_id_seq OWNED BY public.users.id;

--
-- Name: catalog_commit_receipts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.catalog_commit_receipts (
    id integer NOT NULL,
    user_id integer NOT NULL,
    idempotency_key character varying(100) NOT NULL,
    endpoint character varying(100) NOT NULL,
    request_fingerprint character varying(64) NOT NULL,
    response_json json NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: catalog_issues; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.catalog_issues (
    id bigint NOT NULL,
    canonical_external_identity_id integer NOT NULL,
    catalog_series_id bigint,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: catalog_series; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.catalog_series (
    id bigint NOT NULL,
    canonical_external_identity_id integer NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: cbl_adoption_receipts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.cbl_adoption_receipts (
    id integer NOT NULL,
    user_id integer NOT NULL,
    cbl_source_list_id integer NOT NULL,
    plan_id integer NOT NULL,
    request_fingerprint character varying(64) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    response_json jsonb
);

--
-- Name: cbl_source_entries; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.cbl_source_entries (
    id integer NOT NULL,
    list_id integer NOT NULL,
    "position" integer NOT NULL,
    series_name character varying(500) NOT NULL,
    issue_number character varying(100) NOT NULL,
    volume_year integer,
    publication_year integer,
    external_series_identity_id integer,
    external_issue_identity_id integer,
    created_at timestamp with time zone NOT NULL
);

--
-- Name: cbl_source_lists; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.cbl_source_lists (
    id integer NOT NULL,
    source_id integer NOT NULL,
    source_path character varying(1000) NOT NULL,
    name character varying(500) NOT NULL,
    declared_issue_count integer,
    content_hash character varying(64) NOT NULL,
    revision_sha character varying(64) NOT NULL,
    active boolean NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: cbl_sources; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.cbl_sources (
    id integer NOT NULL,
    repository character varying(255) NOT NULL,
    revision_sha character varying(64) NOT NULL,
    synced_at timestamp with time zone NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL
);

--
-- Name: collection_exclusions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.collection_exclusions (
    id integer NOT NULL,
    user_id integer NOT NULL,
    provider character varying(50),
    external_volume_id character varying(100),
    thread_id integer,
    issue_id integer,
    created_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_collection_exclusion_exactly_one_target CHECK (((num_nonnulls(external_volume_id, thread_id, issue_id) = 1) AND ((provider IS NULL) = (external_volume_id IS NULL)))),
    CONSTRAINT ck_collection_exclusion_positive_ids CHECK ((((thread_id IS NULL) OR (thread_id > 0)) AND ((issue_id IS NULL) OR (issue_id > 0))))
);

--
-- Name: continuity_plans; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.continuity_plans (
    id integer NOT NULL,
    user_id integer NOT NULL,
    name character varying(200) NOT NULL,
    ordering_mode character varying(32) NOT NULL,
    nodes_json json NOT NULL,
    lanes_json json NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_continuity_plans_ordering_mode CHECK (((ordering_mode)::text = ANY (ARRAY[('informational'::character varying)::text, ('strict_sequential'::character varying)::text])))
);

--
-- Name: continuity_rule_selected_members; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.continuity_rule_selected_members (
    id integer NOT NULL,
    rule_id integer NOT NULL,
    issue_id integer NOT NULL
);

--
-- Name: continuity_rules; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.continuity_rules (
    id integer NOT NULL,
    user_id integer NOT NULL,
    source_type character varying(20) NOT NULL,
    source_id integer NOT NULL,
    target_type character varying(20) NOT NULL,
    target_id integer NOT NULL,
    satisfaction_type character varying(32) NOT NULL,
    checkpoint_issue_id integer,
    note character varying(500),
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    legacy_dependency_id integer,
    convergence_targets json,
    CONSTRAINT ck_continuity_rule_checkpoint_shape CHECK (((((satisfaction_type)::text = 'checkpoint'::text) AND (checkpoint_issue_id IS NOT NULL)) OR (((satisfaction_type)::text = 'converged'::text) AND (convergence_targets IS NOT NULL) AND ((convergence_targets)::text <> 'null'::text)) OR (((satisfaction_type)::text <> ALL (ARRAY[('checkpoint'::character varying)::text, ('converged'::character varying)::text])) AND (checkpoint_issue_id IS NULL) AND ((convergence_targets IS NULL) OR ((convergence_targets)::text = 'null'::text))))),
    CONSTRAINT ck_continuity_rule_not_self CHECK (((NOT (((source_type)::text = (target_type)::text) AND (source_id = target_id))) OR ((satisfaction_type)::text = 'converged'::text))),
    CONSTRAINT ck_continuity_rule_satisfaction_type CHECK (((satisfaction_type)::text = ANY (ARRAY[('item_read'::character varying)::text, ('all_members_read'::character varying)::text, ('checkpoint'::character varying)::text, ('selected_members_read'::character varying)::text, ('converged'::character varying)::text]))),
    CONSTRAINT ck_continuity_rule_source_type CHECK (((source_type)::text = ANY (ARRAY[('issue'::character varying)::text, ('crossover'::character varying)::text]))),
    CONSTRAINT ck_continuity_rule_target_type CHECK (((target_type)::text = ANY (ARRAY[('issue'::character varying)::text, ('crossover'::character varying)::text])))
);

--
-- Name: custom_cbl_entries; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.custom_cbl_entries (
    id integer NOT NULL,
    list_id integer NOT NULL,
    issue_id integer NOT NULL,
    "position" integer NOT NULL,
    created_at timestamp with time zone NOT NULL,
    is_checkpoint boolean DEFAULT false NOT NULL,
    checkpoint_target_issue_ids json DEFAULT '[]'::json NOT NULL,
    gate character varying(14) DEFAULT 'none'::character varying NOT NULL,
    skipped boolean DEFAULT false NOT NULL,
    CONSTRAINT ck_custom_cbl_entries_gate CHECK (((gate)::text = ANY (ARRAY[('none'::character varying)::text, ('hold'::character varying)::text, ('after_previous'::character varying)::text])))
);

--
-- Name: custom_cbl_lists; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.custom_cbl_lists (
    id integer NOT NULL,
    user_id integer NOT NULL,
    name character varying(200) NOT NULL,
    description text,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    mode character varying(6) DEFAULT 'loose'::character varying NOT NULL,
    overlap_decisions_updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_custom_cbl_lists_mode CHECK (((mode)::text = ANY (ARRAY[('strict'::character varying)::text, ('loose'::character varying)::text])))
);

--
-- Name: custom_cbl_overlap_decisions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.custom_cbl_overlap_decisions (
    id integer NOT NULL,
    user_id integer NOT NULL,
    list_id integer NOT NULL,
    continuing_external_identity_id integer NOT NULL,
    waiting_external_identity_id integer NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_custom_cbl_overlap_decision_distinct_volumes CHECK ((continuing_external_identity_id <> waiting_external_identity_id))
);

--
-- Name: custom_cbl_replacement_snapshots; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.custom_cbl_replacement_snapshots (
    id integer NOT NULL,
    user_id integer NOT NULL,
    list_id integer NOT NULL,
    source_list_id integer NOT NULL,
    source_revision_sha character varying(64) NOT NULL,
    source_content_hash character varying(64) NOT NULL,
    idempotency_key character varying(200),
    list_version_before integer NOT NULL,
    list_version_after integer NOT NULL,
    before_state_json jsonb NOT NULL,
    after_state_json jsonb NOT NULL,
    response_json jsonb,
    undo_idempotency_key character varying(200),
    undo_response_json jsonb,
    undone_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL
);

--
-- Name: custom_cbl_source_links; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.custom_cbl_source_links (
    id integer NOT NULL,
    user_id integer NOT NULL,
    cbl_source_list_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    source_revision_sha character varying(64) NOT NULL,
    source_content_hash character varying(64) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    list_version integer DEFAULT 0 NOT NULL,
    selections_json jsonb,
    overlap_decisions_json jsonb
);

--
-- Name: delivery_records; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.delivery_records (
    id integer NOT NULL,
    source_repository character varying(255) NOT NULL,
    target_repository character varying(255) NOT NULL,
    target_branch character varying(255) NOT NULL,
    target_pr_number integer,
    target_merge_sha character varying(64),
    issue_number integer,
    status character varying(50) NOT NULL,
    worker_id character varying(100) NOT NULL,
    error_message text,
    metadata_json json NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone NOT NULL,
    CONSTRAINT ck_delivery_status CHECK (((status)::text = ANY (ARRAY[('pending'::character varying)::text, ('branch_created'::character varying)::text, ('pr_opened'::character varying)::text, ('merged'::character varying)::text, ('failed'::character varying)::text, ('released'::character varying)::text]))),
    CONSTRAINT ck_delivery_target_repo CHECK (((target_repository)::text = ANY (ARRAY[('JoshCLWren/comic-pile'::character varying)::text, ('JoshCLWren/Latticery'::character varying)::text])))
);

--
-- Name: dependencies; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.dependencies (
    id integer NOT NULL,
    created_at timestamp with time zone NOT NULL,
    source_issue_id integer NOT NULL,
    target_issue_id integer NOT NULL,
    note character varying(255),
    origin character varying(20),
    classification character varying(1),
    provenance character varying(2000),
    CONSTRAINT ck_dependency_classification CHECK (((classification IS NULL) OR ((classification)::text = ANY (ARRAY[('A'::character varying)::text, ('B'::character varying)::text, ('C'::character varying)::text, ('D'::character varying)::text])))),
    CONSTRAINT ck_dependency_converted_provenance CHECK ((((origin)::text IS DISTINCT FROM 'converted'::text) OR ((classification IS NOT NULL) AND (provenance IS NOT NULL)))),
    CONSTRAINT ck_dependency_exactly_one_type CHECK (((source_issue_id IS NOT NULL) AND (target_issue_id IS NOT NULL))),
    CONSTRAINT ck_dependency_origin CHECK (((origin IS NULL) OR ((origin)::text = ANY (ARRAY[('reader'::character varying)::text, ('converted'::character varying)::text]))))
);

--
-- Name: dependency_group_memberships; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.dependency_group_memberships (
    id integer NOT NULL,
    group_id integer NOT NULL,
    thread_id integer,
    issue_id integer,
    sequence_order integer,
    CONSTRAINT ck_dependency_group_membership_one_target CHECK ((((thread_id IS NOT NULL) AND (issue_id IS NULL)) OR ((thread_id IS NULL) AND (issue_id IS NOT NULL))))
);

--
-- Name: dependency_groups; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.dependency_groups (
    id integer NOT NULL,
    user_id integer NOT NULL,
    name character varying(120) NOT NULL,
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
