--
-- Name: SCHEMA public; Type: COMMENT; Schema: -; Owner: -
--

COMMENT ON SCHEMA public IS 'standard public schema';

--
-- Name: catalog_commit_receipts catalog_commit_receipts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_commit_receipts
    ADD CONSTRAINT catalog_commit_receipts_pkey PRIMARY KEY (id);

--
-- Name: catalog_commit_receipts uq_catalog_commit_receipt_user_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_commit_receipts
    ADD CONSTRAINT uq_catalog_commit_receipt_user_key UNIQUE (user_id, idempotency_key);

--
-- Name: catalog_issues catalog_issues_canonical_external_identity_id_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_issues
    ADD CONSTRAINT catalog_issues_canonical_external_identity_id_key UNIQUE (canonical_external_identity_id);

--
-- Name: catalog_issues catalog_issues_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_issues
    ADD CONSTRAINT catalog_issues_pkey PRIMARY KEY (id);

--
-- Name: catalog_series catalog_series_canonical_external_identity_id_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_series
    ADD CONSTRAINT catalog_series_canonical_external_identity_id_key UNIQUE (canonical_external_identity_id);

--
-- Name: catalog_series catalog_series_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_series
    ADD CONSTRAINT catalog_series_pkey PRIMARY KEY (id);

--
-- Name: cbl_adoption_receipts cbl_adoption_receipts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT cbl_adoption_receipts_pkey PRIMARY KEY (id);

--
-- Name: cbl_adoption_receipts uq_cbl_adoption_receipt_user_list; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT uq_cbl_adoption_receipt_user_list UNIQUE (user_id, cbl_source_list_id);

--
-- Name: cbl_source_entries cbl_source_entries_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries
    ADD CONSTRAINT cbl_source_entries_pkey PRIMARY KEY (id);

--
-- Name: cbl_source_entries uq_cbl_source_entry_position; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries
    ADD CONSTRAINT uq_cbl_source_entry_position UNIQUE (list_id, "position");

--
-- Name: cbl_source_lists cbl_source_lists_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_lists
    ADD CONSTRAINT cbl_source_lists_pkey PRIMARY KEY (id);

--
-- Name: cbl_source_lists uq_cbl_source_list_path; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_lists
    ADD CONSTRAINT uq_cbl_source_list_path UNIQUE (source_id, source_path);

--
-- Name: cbl_sources cbl_sources_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_sources
    ADD CONSTRAINT cbl_sources_pkey PRIMARY KEY (id);

--
-- Name: cbl_sources cbl_sources_repository_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_sources
    ADD CONSTRAINT cbl_sources_repository_key UNIQUE (repository);

--
-- Name: collection_exclusions collection_exclusions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.collection_exclusions
    ADD CONSTRAINT collection_exclusions_pkey PRIMARY KEY (id);

--
-- Name: continuity_plans continuity_plans_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_plans
    ADD CONSTRAINT continuity_plans_pkey PRIMARY KEY (id);

--
-- Name: continuity_rule_selected_members continuity_rule_selected_members_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rule_selected_members
    ADD CONSTRAINT continuity_rule_selected_members_pkey PRIMARY KEY (id);

--
-- Name: continuity_rule_selected_members uq_continuity_rule_selected_member; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rule_selected_members
    ADD CONSTRAINT uq_continuity_rule_selected_member UNIQUE (rule_id, issue_id);

--
-- Name: continuity_rules continuity_rules_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT continuity_rules_pkey PRIMARY KEY (id);

--
-- Name: continuity_rules uq_continuity_rule_edge; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT uq_continuity_rule_edge UNIQUE (user_id, source_type, source_id, target_type, target_id);

--
-- Name: continuity_rules uq_continuity_rules_legacy_dependency_id; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT uq_continuity_rules_legacy_dependency_id UNIQUE (legacy_dependency_id);

--
-- Name: custom_cbl_entries custom_cbl_entries_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries
    ADD CONSTRAINT custom_cbl_entries_pkey PRIMARY KEY (id);

--
-- Name: custom_cbl_entries uq_custom_cbl_entry_issue; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries
    ADD CONSTRAINT uq_custom_cbl_entry_issue UNIQUE (list_id, issue_id);

--
-- Name: custom_cbl_entries uq_custom_cbl_entry_position; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries
    ADD CONSTRAINT uq_custom_cbl_entry_position UNIQUE (list_id, "position");

--
-- Name: custom_cbl_lists custom_cbl_lists_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_lists
    ADD CONSTRAINT custom_cbl_lists_pkey PRIMARY KEY (id);

--
-- Name: custom_cbl_lists uq_custom_cbl_lists_id_user; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_lists
    ADD CONSTRAINT uq_custom_cbl_lists_id_user UNIQUE (id, user_id);

--
-- Name: custom_cbl_overlap_decisions custom_cbl_overlap_decisions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT custom_cbl_overlap_decisions_pkey PRIMARY KEY (id);

--
-- Name: custom_cbl_overlap_decisions uq_custom_cbl_overlap_decision_pair; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT uq_custom_cbl_overlap_decision_pair UNIQUE (list_id, continuing_external_identity_id, waiting_external_identity_id);

--
-- Name: custom_cbl_replacement_snapshots custom_cbl_replacement_snapshots_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_replacement_snapshots
    ADD CONSTRAINT custom_cbl_replacement_snapshots_pkey PRIMARY KEY (id);

--
-- Name: custom_cbl_source_links custom_cbl_source_links_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT custom_cbl_source_links_pkey PRIMARY KEY (id);

--
-- Name: custom_cbl_source_links uq_custom_cbl_source_link_list; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT uq_custom_cbl_source_link_list UNIQUE (custom_cbl_list_id);

--
-- Name: custom_cbl_source_links uq_custom_cbl_source_link_user_source; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT uq_custom_cbl_source_link_user_source UNIQUE (user_id, cbl_source_list_id);

--
-- Name: delivery_records delivery_records_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.delivery_records
    ADD CONSTRAINT delivery_records_pkey PRIMARY KEY (id);

--
-- Name: dependencies dependencies_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependencies
    ADD CONSTRAINT dependencies_pkey PRIMARY KEY (id);

--
-- Name: dependencies uq_dependency_issue_edge; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependencies
    ADD CONSTRAINT uq_dependency_issue_edge UNIQUE (source_issue_id, target_issue_id);

--
-- Name: dependency_group_memberships dependency_group_memberships_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT dependency_group_memberships_pkey PRIMARY KEY (id);

--
-- Name: dependency_group_memberships uq_dependency_group_issue; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT uq_dependency_group_issue UNIQUE (group_id, issue_id);

--
-- Name: dependency_group_memberships uq_dependency_group_thread; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT uq_dependency_group_thread UNIQUE (group_id, thread_id);

--
-- Name: dependency_groups dependency_groups_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_groups
    ADD CONSTRAINT dependency_groups_pkey PRIMARY KEY (id);

--
-- Name: dependency_groups uq_dependency_groups_user_name; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_groups
    ADD CONSTRAINT uq_dependency_groups_user_name UNIQUE (user_id, name);

--
-- Name: events events_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_pkey PRIMARY KEY (id);

--
-- Name: external_identities external_identities_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.external_identities
    ADD CONSTRAINT external_identities_pkey PRIMARY KEY (id);

--
-- Name: external_identities uq_external_identity_provider_entity; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.external_identities
    ADD CONSTRAINT uq_external_identity_provider_entity UNIQUE (provider, entity_type, external_id);

--
-- Name: failed_login_attempts failed_login_attempts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.failed_login_attempts
    ADD CONSTRAINT failed_login_attempts_pkey PRIMARY KEY (id);

--
-- Name: github_issue_submission_limits github_issue_submission_limits_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.github_issue_submission_limits
    ADD CONSTRAINT github_issue_submission_limits_pkey PRIMARY KEY (user_id);

--
-- Name: issue_duplicate_reconciliations issue_duplicate_reconciliations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_duplicate_reconciliations
    ADD CONSTRAINT issue_duplicate_reconciliations_pkey PRIMARY KEY (id);

--
-- Name: issue_external_identity_mappings issue_external_identity_mappings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_external_identity_mappings
    ADD CONSTRAINT issue_external_identity_mappings_pkey PRIMARY KEY (id);

--
-- Name: issue_external_identity_mappings uq_issue_external_identity_mapping; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_external_identity_mappings
    ADD CONSTRAINT uq_issue_external_identity_mapping UNIQUE (issue_id, external_identity_id);

--
-- Name: issue_metadata_corrections issue_metadata_corrections_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_metadata_corrections
    ADD CONSTRAINT issue_metadata_corrections_pkey PRIMARY KEY (id);

--
-- Name: issue_read_operation_items issue_read_operation_items_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operation_items
    ADD CONSTRAINT issue_read_operation_items_pkey PRIMARY KEY (id);

--
-- Name: issue_read_operations issue_read_operations_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operations
    ADD CONSTRAINT issue_read_operations_pkey PRIMARY KEY (id);

--
-- Name: issues issues_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT issues_pkey PRIMARY KEY (id);

--
-- Name: issues uq_issue_thread_number; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT uq_issue_thread_number UNIQUE (thread_id, issue_number);

--
-- Name: issues uq_issue_thread_position; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT uq_issue_thread_position UNIQUE (thread_id, "position") DEFERRABLE INITIALLY DEFERRED;

--
-- Name: issues uq_issues_thread_id_id; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT uq_issues_thread_id_id UNIQUE (thread_id, id);

--
-- Name: migration_data_deletion_audit migration_data_deletion_audit_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.migration_data_deletion_audit
    ADD CONSTRAINT migration_data_deletion_audit_pkey PRIMARY KEY (id);

--
-- Name: password_reset_tokens password_reset_tokens_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT password_reset_tokens_pkey PRIMARY KEY (id);

--
-- Name: password_reset_tokens uq_password_reset_token_digest; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT uq_password_reset_token_digest UNIQUE (token_digest);

--
-- Name: perf_alarm_counters perf_alarm_counters_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.perf_alarm_counters
    ADD CONSTRAINT perf_alarm_counters_pkey PRIMARY KEY (fingerprint, utc_day);

--
-- Name: perf_alarm_incidents perf_alarm_incidents_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.perf_alarm_incidents
    ADD CONSTRAINT perf_alarm_incidents_pkey PRIMARY KEY (fingerprint);

--
-- Name: performance_metrics performance_metrics_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.performance_metrics
    ADD CONSTRAINT performance_metrics_pkey PRIMARY KEY (id);

--
-- Name: queue_exclusion_groups queue_exclusion_groups_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.queue_exclusion_groups
    ADD CONSTRAINT queue_exclusion_groups_pkey PRIMARY KEY (id);

--
-- Name: reading_order_items reading_order_items_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_order_items
    ADD CONSTRAINT reading_order_items_pkey PRIMARY KEY (id);

--
-- Name: reading_orders reading_orders_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_orders
    ADD CONSTRAINT reading_orders_pkey PRIMARY KEY (id);

--
-- Name: reading_plan_dependencies reading_plan_dependencies_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_dependencies
    ADD CONSTRAINT reading_plan_dependencies_pkey PRIMARY KEY (plan_id, dependency_id);

--
-- Name: reading_plan_issues reading_plan_issues_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT reading_plan_issues_pkey PRIMARY KEY (plan_id, occurrence_id);

--
-- Name: reading_plan_issues uq_reading_plan_issue_lane_position; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT uq_reading_plan_issue_lane_position UNIQUE (plan_id, lane_id, display_position);

--
-- Name: reading_plan_issues uq_reading_plan_issue_once_per_plan; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT uq_reading_plan_issue_once_per_plan UNIQUE (plan_id, issue_id);

--
-- Name: reading_plan_release_sources reading_plan_release_sources_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_pkey PRIMARY KEY (id);

--
-- Name: reading_plan_release_sources uq_release_source_once_per_plan_thread_volume; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT uq_release_source_once_per_plan_thread_volume UNIQUE (plan_id, thread_id, external_identity_id);

--
-- Name: reading_plan_source_placements reading_plan_source_placements_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT reading_plan_source_placements_pkey PRIMARY KEY (id);

--
-- Name: reading_plan_source_placements uq_reading_plan_source_placement; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT uq_reading_plan_source_placement UNIQUE NULLS NOT DISTINCT (plan_id, occurrence_id, plan_source_id, source_position);

--
-- Name: reading_plan_sources reading_plan_sources_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_pkey PRIMARY KEY (id);

--
-- Name: reading_plan_sources uq_reading_plan_source_snapshot; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT uq_reading_plan_source_snapshot UNIQUE NULLS NOT DISTINCT (plan_id, raw_source_path, repository, source_path, revision_sha, content_hash);

--
-- Name: recommendation_contexts recommendation_contexts_event_id_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recommendation_contexts
    ADD CONSTRAINT recommendation_contexts_event_id_key UNIQUE (event_id);

--
-- Name: recommendation_contexts recommendation_contexts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recommendation_contexts
    ADD CONSTRAINT recommendation_contexts_pkey PRIMARY KEY (id);

--
-- Name: releases releases_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.releases
    ADD CONSTRAINT releases_pkey PRIMARY KEY (id);

--
-- Name: releases uq_release_source_merge_sha; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.releases
    ADD CONSTRAINT uq_release_source_merge_sha UNIQUE (source_repository, source_merge_sha);

--
-- Name: releases uq_release_source_pr; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.releases
    ADD CONSTRAINT uq_release_source_pr UNIQUE (source_repository, source_pr_number);

--
-- Name: revoked_tokens pk_revoked_tokens; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.revoked_tokens
    ADD CONSTRAINT pk_revoked_tokens PRIMARY KEY (id);

--
-- Name: revoked_tokens uq_revoked_tokens_jti; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.revoked_tokens
    ADD CONSTRAINT uq_revoked_tokens_jti UNIQUE (jti);

--
-- Name: sessions sessions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_pkey PRIMARY KEY (id);

--
-- Name: snapshots snapshots_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots
    ADD CONSTRAINT snapshots_pkey PRIMARY KEY (id);

--
-- Name: tag_assignments tag_assignments_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_assignments
    ADD CONSTRAINT tag_assignments_pkey PRIMARY KEY (id);

--
-- Name: tags tags_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_pkey PRIMARY KEY (id);

--
-- Name: taste_signals taste_signals_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.taste_signals
    ADD CONSTRAINT taste_signals_pkey PRIMARY KEY (id);

--
-- Name: taste_signals uq_taste_signal_user_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.taste_signals
    ADD CONSTRAINT uq_taste_signal_user_key UNIQUE (user_id, signal_type, external_key);

--
-- Name: thread_external_series_mappings thread_external_series_mappings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT thread_external_series_mappings_pkey PRIMARY KEY (id);

--
-- Name: thread_external_series_mappings uq_thread_external_series_mapping; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT uq_thread_external_series_mapping UNIQUE (thread_id, external_identity_id);

--
-- Name: threads threads_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_pkey PRIMARY KEY (id);

--
-- Name: user_preferences uq_user_preferences_user_id; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_preferences
    ADD CONSTRAINT uq_user_preferences_user_id UNIQUE (user_id);

--
-- Name: user_preferences user_preferences_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_preferences
    ADD CONSTRAINT user_preferences_pkey PRIMARY KEY (id);

--
-- Name: users uq_users_email; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users
    ADD CONSTRAINT uq_users_email UNIQUE (email);

--
-- Name: users users_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_pkey PRIMARY KEY (id);

--
-- Name: users users_username_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_username_key UNIQUE (username);

--
-- Name: catalog_commit_receipts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_commit_receipts ALTER COLUMN id SET DEFAULT nextval('public.catalog_commit_receipts_id_seq'::regclass);

--
-- Name: catalog_issues id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_issues ALTER COLUMN id SET DEFAULT nextval('public.catalog_issues_id_seq'::regclass);

--
-- Name: catalog_series id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_series ALTER COLUMN id SET DEFAULT nextval('public.catalog_series_id_seq'::regclass);

--
-- Name: cbl_adoption_receipts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts ALTER COLUMN id SET DEFAULT nextval('public.cbl_adoption_receipts_id_seq'::regclass);

--
-- Name: cbl_source_entries id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries ALTER COLUMN id SET DEFAULT nextval('public.cbl_source_entries_id_seq'::regclass);

--
-- Name: cbl_source_lists id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_lists ALTER COLUMN id SET DEFAULT nextval('public.cbl_source_lists_id_seq'::regclass);

--
-- Name: cbl_sources id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_sources ALTER COLUMN id SET DEFAULT nextval('public.cbl_sources_id_seq'::regclass);

--
-- Name: collection_exclusions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.collection_exclusions ALTER COLUMN id SET DEFAULT nextval('public.collection_exclusions_id_seq'::regclass);

--
-- Name: continuity_plans id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_plans ALTER COLUMN id SET DEFAULT nextval('public.continuity_plans_id_seq'::regclass);

--
-- Name: continuity_rule_selected_members id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rule_selected_members ALTER COLUMN id SET DEFAULT nextval('public.continuity_rule_selected_members_id_seq'::regclass);

--
-- Name: continuity_rules id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules ALTER COLUMN id SET DEFAULT nextval('public.continuity_rules_id_seq'::regclass);

--
-- Name: custom_cbl_entries id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries ALTER COLUMN id SET DEFAULT nextval('public.custom_cbl_entries_id_seq'::regclass);

--
-- Name: custom_cbl_lists id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_lists ALTER COLUMN id SET DEFAULT nextval('public.custom_cbl_lists_id_seq'::regclass);

--
-- Name: custom_cbl_overlap_decisions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions ALTER COLUMN id SET DEFAULT nextval('public.custom_cbl_overlap_decisions_id_seq'::regclass);

--
-- Name: custom_cbl_replacement_snapshots id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_replacement_snapshots ALTER COLUMN id SET DEFAULT nextval('public.custom_cbl_replacement_snapshots_id_seq'::regclass);

--
-- Name: custom_cbl_source_links id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links ALTER COLUMN id SET DEFAULT nextval('public.custom_cbl_source_links_id_seq'::regclass);

--
-- Name: delivery_records id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.delivery_records ALTER COLUMN id SET DEFAULT nextval('public.delivery_records_id_seq'::regclass);

--
-- Name: dependencies id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependencies ALTER COLUMN id SET DEFAULT nextval('public.dependencies_id_seq'::regclass);

--
-- Name: dependency_group_memberships id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships ALTER COLUMN id SET DEFAULT nextval('public.dependency_group_memberships_id_seq'::regclass);

--
-- Name: dependency_groups id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_groups ALTER COLUMN id SET DEFAULT nextval('public.dependency_groups_id_seq'::regclass);

--
-- Name: events id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events ALTER COLUMN id SET DEFAULT nextval('public.events_id_seq'::regclass);

--
-- Name: external_identities id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.external_identities ALTER COLUMN id SET DEFAULT nextval('public.external_identities_id_seq'::regclass);

--
-- Name: failed_login_attempts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.failed_login_attempts ALTER COLUMN id SET DEFAULT nextval('public.failed_login_attempts_id_seq'::regclass);

--
-- Name: issue_duplicate_reconciliations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_duplicate_reconciliations ALTER COLUMN id SET DEFAULT nextval('public.issue_duplicate_reconciliations_id_seq'::regclass);

--
-- Name: issue_external_identity_mappings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_external_identity_mappings ALTER COLUMN id SET DEFAULT nextval('public.issue_external_identity_mappings_id_seq'::regclass);

--
-- Name: issue_metadata_corrections id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_metadata_corrections ALTER COLUMN id SET DEFAULT nextval('public.issue_metadata_corrections_id_seq'::regclass);

--
-- Name: issue_read_operation_items id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operation_items ALTER COLUMN id SET DEFAULT nextval('public.issue_read_operation_items_id_seq'::regclass);

--
-- Name: issue_read_operations id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operations ALTER COLUMN id SET DEFAULT nextval('public.issue_read_operations_id_seq'::regclass);

--
-- Name: issues id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues ALTER COLUMN id SET DEFAULT nextval('public.issues_id_seq'::regclass);

--
-- Name: migration_data_deletion_audit id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.migration_data_deletion_audit ALTER COLUMN id SET DEFAULT nextval('public.migration_data_deletion_audit_id_seq'::regclass);

--
-- Name: password_reset_tokens id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.password_reset_tokens ALTER COLUMN id SET DEFAULT nextval('public.password_reset_tokens_id_seq'::regclass);

--
-- Name: performance_metrics id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.performance_metrics ALTER COLUMN id SET DEFAULT nextval('public.performance_metrics_id_seq'::regclass);

--
-- Name: queue_exclusion_groups id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.queue_exclusion_groups ALTER COLUMN id SET DEFAULT nextval('public.queue_exclusion_groups_id_seq'::regclass);

--
-- Name: reading_order_items id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_order_items ALTER COLUMN id SET DEFAULT nextval('public.reading_order_items_id_seq'::regclass);

--
-- Name: reading_orders id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_orders ALTER COLUMN id SET DEFAULT nextval('public.reading_orders_id_seq'::regclass);

--
-- Name: reading_plan_release_sources id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources ALTER COLUMN id SET DEFAULT nextval('public.reading_plan_release_sources_id_seq'::regclass);

--
-- Name: reading_plan_source_placements id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements ALTER COLUMN id SET DEFAULT nextval('public.reading_plan_source_placements_id_seq'::regclass);

--
-- Name: reading_plan_sources id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources ALTER COLUMN id SET DEFAULT nextval('public.reading_plan_sources_id_seq'::regclass);

--
-- Name: recommendation_contexts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recommendation_contexts ALTER COLUMN id SET DEFAULT nextval('public.recommendation_contexts_id_seq'::regclass);

--
-- Name: releases id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.releases ALTER COLUMN id SET DEFAULT nextval('public.releases_id_seq'::regclass);

--
-- Name: revoked_tokens id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.revoked_tokens ALTER COLUMN id SET DEFAULT nextval('public.revoked_tokens_id_seq'::regclass);

--
-- Name: sessions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions ALTER COLUMN id SET DEFAULT nextval('public.sessions_id_seq'::regclass);

--
-- Name: snapshots id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots ALTER COLUMN id SET DEFAULT nextval('public.snapshots_id_seq'::regclass);

--
-- Name: tag_assignments id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_assignments ALTER COLUMN id SET DEFAULT nextval('public.tag_assignments_id_seq'::regclass);

--
-- Name: tags id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags ALTER COLUMN id SET DEFAULT nextval('public.tags_id_seq'::regclass);

--
-- Name: taste_signals id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.taste_signals ALTER COLUMN id SET DEFAULT nextval('public.taste_signals_id_seq'::regclass);

--
-- Name: thread_external_series_mappings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings ALTER COLUMN id SET DEFAULT nextval('public.thread_external_series_mappings_id_seq'::regclass);

--
-- Name: threads id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads ALTER COLUMN id SET DEFAULT nextval('public.threads_id_seq'::regclass);

--
-- Name: user_preferences id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_preferences ALTER COLUMN id SET DEFAULT nextval('public.user_preferences_id_seq'::regclass);

--
-- Name: users id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.users ALTER COLUMN id SET DEFAULT nextval('public.users_id_seq'::regclass);

--
-- Name: catalog_commit_receipts catalog_commit_receipts_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_commit_receipts
    ADD CONSTRAINT catalog_commit_receipts_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: catalog_issues catalog_issues_canonical_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_issues
    ADD CONSTRAINT catalog_issues_canonical_external_identity_id_fkey FOREIGN KEY (canonical_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: catalog_issues catalog_issues_catalog_series_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_issues
    ADD CONSTRAINT catalog_issues_catalog_series_id_fkey FOREIGN KEY (catalog_series_id) REFERENCES public.catalog_series(id) ON DELETE SET NULL;

--
-- Name: catalog_series catalog_series_canonical_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.catalog_series
    ADD CONSTRAINT catalog_series_canonical_external_identity_id_fkey FOREIGN KEY (canonical_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: cbl_adoption_receipts cbl_adoption_receipts_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT cbl_adoption_receipts_cbl_source_list_id_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE;

--
-- Name: cbl_adoption_receipts cbl_adoption_receipts_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT cbl_adoption_receipts_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: cbl_adoption_receipts cbl_adoption_receipts_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_adoption_receipts
    ADD CONSTRAINT cbl_adoption_receipts_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: cbl_source_entries cbl_source_entries_external_issue_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries
    ADD CONSTRAINT cbl_source_entries_external_issue_identity_id_fkey FOREIGN KEY (external_issue_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

--
-- Name: cbl_source_entries cbl_source_entries_external_series_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries
    ADD CONSTRAINT cbl_source_entries_external_series_identity_id_fkey FOREIGN KEY (external_series_identity_id) REFERENCES public.external_identities(id) ON DELETE SET NULL;

--
-- Name: cbl_source_entries cbl_source_entries_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_entries
    ADD CONSTRAINT cbl_source_entries_list_id_fkey FOREIGN KEY (list_id) REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE;

--
-- Name: cbl_source_lists cbl_source_lists_source_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.cbl_source_lists
    ADD CONSTRAINT cbl_source_lists_source_id_fkey FOREIGN KEY (source_id) REFERENCES public.cbl_sources(id) ON DELETE CASCADE;

--
-- Name: collection_exclusions collection_exclusions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.collection_exclusions
    ADD CONSTRAINT collection_exclusions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: continuity_plans continuity_plans_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_plans
    ADD CONSTRAINT continuity_plans_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: continuity_rule_selected_members continuity_rule_selected_members_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rule_selected_members
    ADD CONSTRAINT continuity_rule_selected_members_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: continuity_rule_selected_members continuity_rule_selected_members_rule_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rule_selected_members
    ADD CONSTRAINT continuity_rule_selected_members_rule_id_fkey FOREIGN KEY (rule_id) REFERENCES public.continuity_rules(id) ON DELETE CASCADE;

--
-- Name: continuity_rules continuity_rules_checkpoint_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT continuity_rules_checkpoint_issue_id_fkey FOREIGN KEY (checkpoint_issue_id) REFERENCES public.issues(id) ON DELETE RESTRICT;

--
-- Name: continuity_rules continuity_rules_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT continuity_rules_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: continuity_rules fk_continuity_rules_legacy_dependency_id_dependencies; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.continuity_rules
    ADD CONSTRAINT fk_continuity_rules_legacy_dependency_id_dependencies FOREIGN KEY (legacy_dependency_id) REFERENCES public.dependencies(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_entries custom_cbl_entries_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries
    ADD CONSTRAINT custom_cbl_entries_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_entries custom_cbl_entries_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_entries
    ADD CONSTRAINT custom_cbl_entries_list_id_fkey FOREIGN KEY (list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_lists custom_cbl_lists_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_lists
    ADD CONSTRAINT custom_cbl_lists_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_overlap_decisions custom_cbl_overlap_decisions_continuing_external_identity__fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT custom_cbl_overlap_decisions_continuing_external_identity__fkey FOREIGN KEY (continuing_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: custom_cbl_overlap_decisions custom_cbl_overlap_decisions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT custom_cbl_overlap_decisions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_overlap_decisions custom_cbl_overlap_decisions_waiting_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT custom_cbl_overlap_decisions_waiting_external_identity_id_fkey FOREIGN KEY (waiting_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: custom_cbl_overlap_decisions fk_custom_cbl_overlap_decision_owner_list; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_overlap_decisions
    ADD CONSTRAINT fk_custom_cbl_overlap_decision_owner_list FOREIGN KEY (list_id, user_id) REFERENCES public.custom_cbl_lists(id, user_id) ON DELETE CASCADE;

--
-- Name: custom_cbl_source_links custom_cbl_source_links_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT custom_cbl_source_links_cbl_source_list_id_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_source_links custom_cbl_source_links_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT custom_cbl_source_links_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: custom_cbl_source_links custom_cbl_source_links_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.custom_cbl_source_links
    ADD CONSTRAINT custom_cbl_source_links_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: dependencies fk_dependencies_source_issue_id_issues; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependencies
    ADD CONSTRAINT fk_dependencies_source_issue_id_issues FOREIGN KEY (source_issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: dependencies fk_dependencies_target_issue_id_issues; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependencies
    ADD CONSTRAINT fk_dependencies_target_issue_id_issues FOREIGN KEY (target_issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: dependency_group_memberships dependency_group_memberships_group_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT dependency_group_memberships_group_id_fkey FOREIGN KEY (group_id) REFERENCES public.dependency_groups(id) ON DELETE CASCADE;

--
-- Name: dependency_group_memberships dependency_group_memberships_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT dependency_group_memberships_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: dependency_group_memberships dependency_group_memberships_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_group_memberships
    ADD CONSTRAINT dependency_group_memberships_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: dependency_groups dependency_groups_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.dependency_groups
    ADD CONSTRAINT dependency_groups_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: events events_session_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_session_id_fkey FOREIGN KEY (session_id) REFERENCES public.sessions(id) ON DELETE SET NULL;

--
-- Name: events events_source_roll_event_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_source_roll_event_id_fkey FOREIGN KEY (source_roll_event_id) REFERENCES public.events(id) ON DELETE SET NULL;

--
-- Name: events events_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT events_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: events fk_events_issue_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT fk_events_issue_id FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: events fk_events_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.events
    ADD CONSTRAINT fk_events_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: github_issue_submission_limits fk_github_issue_submission_limits_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.github_issue_submission_limits
    ADD CONSTRAINT fk_github_issue_submission_limits_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: issue_duplicate_reconciliations issue_duplicate_reconciliations_canonical_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_duplicate_reconciliations
    ADD CONSTRAINT issue_duplicate_reconciliations_canonical_issue_id_fkey FOREIGN KEY (canonical_issue_id) REFERENCES public.issues(id);

--
-- Name: issue_duplicate_reconciliations issue_duplicate_reconciliations_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_duplicate_reconciliations
    ADD CONSTRAINT issue_duplicate_reconciliations_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id);

--
-- Name: issue_external_identity_mappings issue_external_identity_mappings_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_external_identity_mappings
    ADD CONSTRAINT issue_external_identity_mappings_external_identity_id_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: issue_external_identity_mappings issue_external_identity_mappings_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_external_identity_mappings
    ADD CONSTRAINT issue_external_identity_mappings_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: issue_metadata_corrections issue_metadata_corrections_created_by_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_metadata_corrections
    ADD CONSTRAINT issue_metadata_corrections_created_by_fkey FOREIGN KEY (created_by) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: issue_metadata_corrections issue_metadata_corrections_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_metadata_corrections
    ADD CONSTRAINT issue_metadata_corrections_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: issue_read_operation_items issue_read_operation_items_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operation_items
    ADD CONSTRAINT issue_read_operation_items_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: issue_read_operation_items issue_read_operation_items_operation_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operation_items
    ADD CONSTRAINT issue_read_operation_items_operation_id_fkey FOREIGN KEY (operation_id) REFERENCES public.issue_read_operations(id) ON DELETE CASCADE;

--
-- Name: issue_read_operation_items issue_read_operation_items_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operation_items
    ADD CONSTRAINT issue_read_operation_items_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: issue_read_operations issue_read_operations_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issue_read_operations
    ADD CONSTRAINT issue_read_operations_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: issues issues_catalog_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT issues_catalog_issue_id_fkey FOREIGN KEY (catalog_issue_id) REFERENCES public.catalog_issues(id) ON DELETE SET NULL;

--
-- Name: issues issues_merged_into_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT issues_merged_into_issue_id_fkey FOREIGN KEY (merged_into_issue_id) REFERENCES public.issues(id);

--
-- Name: issues issues_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT issues_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: password_reset_tokens password_reset_tokens_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT password_reset_tokens_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: performance_metrics performance_metrics_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.performance_metrics
    ADD CONSTRAINT performance_metrics_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id);

--
-- Name: queue_exclusion_groups queue_exclusion_groups_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.queue_exclusion_groups
    ADD CONSTRAINT queue_exclusion_groups_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: reading_order_items reading_order_items_reading_order_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_order_items
    ADD CONSTRAINT reading_order_items_reading_order_id_fkey FOREIGN KEY (reading_order_id) REFERENCES public.reading_orders(id);

--
-- Name: reading_order_items reading_order_items_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_order_items
    ADD CONSTRAINT reading_order_items_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id);

--
-- Name: reading_orders reading_orders_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_orders
    ADD CONSTRAINT reading_orders_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id);

--
-- Name: reading_plan_dependencies reading_plan_dependencies_dependency_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--
