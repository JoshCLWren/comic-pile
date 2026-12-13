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
-- Name: global_cbl_definition_adoptions global_cbl_definition_adoptions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ADD CONSTRAINT global_cbl_definition_adoptions_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definition_adoptions uq_global_cbl_definition_adoption_list; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ADD CONSTRAINT uq_global_cbl_definition_adoption_list UNIQUE (custom_cbl_list_id);

--
-- Name: global_cbl_definition_conflicts global_cbl_definition_conflicts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ADD CONSTRAINT global_cbl_definition_conflicts_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definition_conflicts uq_global_cbl_definition_conflict; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ADD CONSTRAINT uq_global_cbl_definition_conflict UNIQUE (definition_id, losing_custom_cbl_list_id);

--
-- Name: global_cbl_definition_entries global_cbl_definition_entries_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries
    ADD CONSTRAINT global_cbl_definition_entries_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definition_entries uq_global_cbl_definition_entry_position; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries
    ADD CONSTRAINT uq_global_cbl_definition_entry_position UNIQUE (definition_id, "position");

--
-- Name: global_cbl_definition_source_links global_cbl_definition_source_links_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_source_links
    ADD CONSTRAINT global_cbl_definition_source_links_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definition_source_links uq_global_cbl_definition_source_link; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_source_links
    ADD CONSTRAINT uq_global_cbl_definition_source_link UNIQUE (definition_id, cbl_source_list_id);

--
-- Name: global_cbl_definition_unresolved_references global_cbl_definition_unresolved_references_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ADD CONSTRAINT global_cbl_definition_unresolved_references_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definitions global_cbl_definitions_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions
    ADD CONSTRAINT global_cbl_definitions_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_definitions uq_global_cbl_definition_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions
    ADD CONSTRAINT uq_global_cbl_definition_key UNIQUE (definition_key);

--
-- Name: global_cbl_migration_snapshots global_cbl_migration_snapshots_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_migration_snapshots
    ADD CONSTRAINT global_cbl_migration_snapshots_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_migration_snapshots uq_global_cbl_migration_snapshot_list; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_migration_snapshots
    ADD CONSTRAINT uq_global_cbl_migration_snapshot_list UNIQUE (custom_cbl_list_id);

--
-- Name: global_cbl_personal_state_snapshots global_cbl_personal_state_snapshots_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT global_cbl_personal_state_snapshots_pkey PRIMARY KEY (id);

--
-- Name: global_cbl_personal_state_snapshots uq_global_cbl_personal_state_snapshot_adoption; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT uq_global_cbl_personal_state_snapshot_adoption UNIQUE (adoption_id);

--
-- Name: global_comicvine_issue_mappings global_comicvine_issue_mappings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ADD CONSTRAINT global_comicvine_issue_mappings_pkey PRIMARY KEY (id);

--
-- Name: global_comicvine_issue_mappings uq_global_comicvine_issue_external_identity; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ADD CONSTRAINT uq_global_comicvine_issue_external_identity UNIQUE (external_identity_id);

--
-- Name: global_comicvine_issue_mappings uq_global_comicvine_issue_identity_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ADD CONSTRAINT uq_global_comicvine_issue_identity_key UNIQUE (identity_key);

--
-- Name: global_comicvine_mapping_conflicts global_comicvine_mapping_conflicts_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ADD CONSTRAINT global_comicvine_mapping_conflicts_pkey PRIMARY KEY (id);

--
-- Name: global_comicvine_mapping_conflicts uq_global_comicvine_mapping_conflict; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ADD CONSTRAINT uq_global_comicvine_mapping_conflict UNIQUE (mapping_kind, edition_key, competing_identity_key);

--
-- Name: global_comicvine_series_mappings global_comicvine_series_mappings_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_series_mappings
    ADD CONSTRAINT global_comicvine_series_mappings_pkey PRIMARY KEY (id);

--
-- Name: global_comicvine_series_mappings uq_global_comicvine_series_external_identity; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_series_mappings
    ADD CONSTRAINT uq_global_comicvine_series_external_identity UNIQUE (external_identity_id);

--
-- Name: global_comicvine_series_mappings uq_global_comicvine_series_identity_key; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_series_mappings
    ADD CONSTRAINT uq_global_comicvine_series_identity_key UNIQUE (identity_key);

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
-- Name: reader_history_records reader_history_records_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reader_history_records
    ADD CONSTRAINT reader_history_records_pkey PRIMARY KEY (id);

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
-- Name: roll_tag_filters roll_tag_filters_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.roll_tag_filters
    ADD CONSTRAINT roll_tag_filters_pkey PRIMARY KEY (user_id);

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
-- Name: global_cbl_definition_adoptions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_adoptions_id_seq'::regclass);

--
-- Name: global_cbl_definition_conflicts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_conflicts_id_seq'::regclass);

--
-- Name: global_cbl_definition_entries id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_entries_id_seq'::regclass);

--
-- Name: global_cbl_definition_source_links id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_source_links ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_source_links_id_seq'::regclass);

--
-- Name: global_cbl_definition_unresolved_references id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definition_unresolved_references_id_seq'::regclass);

--
-- Name: global_cbl_definitions id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_definitions_id_seq'::regclass);

--
-- Name: global_cbl_migration_snapshots id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_migration_snapshots ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_migration_snapshots_id_seq'::regclass);

--
-- Name: global_cbl_personal_state_snapshots id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots ALTER COLUMN id SET DEFAULT nextval('public.global_cbl_personal_state_snapshots_id_seq'::regclass);

--
-- Name: global_comicvine_issue_mappings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_issue_mappings_id_seq'::regclass);

--
-- Name: global_comicvine_mapping_conflicts id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_mapping_conflicts_id_seq'::regclass);

--
-- Name: global_comicvine_series_mappings id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_series_mappings ALTER COLUMN id SET DEFAULT nextval('public.global_comicvine_series_mappings_id_seq'::regclass);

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
-- Name: reader_history_records id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reader_history_records ALTER COLUMN id SET DEFAULT nextval('public.reader_history_records_id_seq'::regclass);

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
-- Name: global_cbl_definition_adoptions global_cbl_definition_adoptions_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ADD CONSTRAINT global_cbl_definition_adoptions_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_adoptions global_cbl_definition_adoptions_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ADD CONSTRAINT global_cbl_definition_adoptions_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_adoptions global_cbl_definition_adoptions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_adoptions
    ADD CONSTRAINT global_cbl_definition_adoptions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_conflicts global_cbl_definition_conflicts_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ADD CONSTRAINT global_cbl_definition_conflicts_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_conflicts global_cbl_definition_conflicts_losing_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ADD CONSTRAINT global_cbl_definition_conflicts_losing_list_id_fkey FOREIGN KEY (losing_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_conflicts global_cbl_definition_conflicts_winning_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_conflicts
    ADD CONSTRAINT global_cbl_definition_conflicts_winning_list_id_fkey FOREIGN KEY (winning_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_entries global_cbl_definition_entries_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries
    ADD CONSTRAINT global_cbl_definition_entries_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_entries global_cbl_definition_entries_external_issue_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries
    ADD CONSTRAINT global_cbl_definition_entries_external_issue_identity_id_fkey FOREIGN KEY (external_issue_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_definition_entries global_cbl_definition_entries_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_entries
    ADD CONSTRAINT global_cbl_definition_entries_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: global_cbl_definition_source_links global_cbl_definition_source_links_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_source_links
    ADD CONSTRAINT global_cbl_definition_source_links_cbl_source_list_id_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_definition_source_links global_cbl_definition_source_links_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_source_links
    ADD CONSTRAINT global_cbl_definition_source_links_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_unresolved_references global_cbl_definition_unresolved_refs_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ADD CONSTRAINT global_cbl_definition_unresolved_refs_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_unresolved_references global_cbl_definition_unresolved_refs_issue_identity_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ADD CONSTRAINT global_cbl_definition_unresolved_refs_issue_identity_fkey FOREIGN KEY (external_issue_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_definition_unresolved_references global_cbl_definition_unresolved_refs_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ADD CONSTRAINT global_cbl_definition_unresolved_refs_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_definition_unresolved_references global_cbl_definition_unresolved_refs_series_identity_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definition_unresolved_references
    ADD CONSTRAINT global_cbl_definition_unresolved_refs_series_identity_fkey FOREIGN KEY (external_series_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_definitions global_cbl_definitions_authority_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions
    ADD CONSTRAINT global_cbl_definitions_authority_custom_cbl_list_id_fkey FOREIGN KEY (authority_custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

--
-- Name: global_cbl_definitions global_cbl_definitions_authority_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions
    ADD CONSTRAINT global_cbl_definitions_authority_user_id_fkey FOREIGN KEY (authority_user_id) REFERENCES public.users(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_definitions global_cbl_definitions_source_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_definitions
    ADD CONSTRAINT global_cbl_definitions_source_cbl_source_list_id_fkey FOREIGN KEY (source_cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE RESTRICT;

--
-- Name: global_cbl_migration_snapshots global_cbl_migration_snapshots_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_migration_snapshots
    ADD CONSTRAINT global_cbl_migration_snapshots_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_personal_state_snapshots global_cbl_personal_state_snapshots_adoption_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT global_cbl_personal_state_snapshots_adoption_id_fkey FOREIGN KEY (adoption_id) REFERENCES public.global_cbl_definition_adoptions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_personal_state_snapshots global_cbl_personal_state_snapshots_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT global_cbl_personal_state_snapshots_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE CASCADE;

--
-- Name: global_cbl_personal_state_snapshots global_cbl_personal_state_snapshots_definition_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT global_cbl_personal_state_snapshots_definition_id_fkey FOREIGN KEY (definition_id) REFERENCES public.global_cbl_definitions(id) ON DELETE CASCADE;

--
-- Name: global_cbl_personal_state_snapshots global_cbl_personal_state_snapshots_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_cbl_personal_state_snapshots
    ADD CONSTRAINT global_cbl_personal_state_snapshots_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: global_comicvine_issue_mappings global_comicvine_issue_ext_identity_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ADD CONSTRAINT global_comicvine_issue_ext_identity_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: global_comicvine_issue_mappings global_comicvine_issue_series_mapping_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_issue_mappings
    ADD CONSTRAINT global_comicvine_issue_series_mapping_fkey FOREIGN KEY (series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL;

--
-- Name: global_comicvine_mapping_conflicts global_comicvine_conflict_competing_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ADD CONSTRAINT global_comicvine_conflict_competing_fkey FOREIGN KEY (competing_external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

--
-- Name: global_comicvine_mapping_conflicts global_comicvine_conflict_issue_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ADD CONSTRAINT global_comicvine_conflict_issue_fkey FOREIGN KEY (winning_issue_mapping_id) REFERENCES public.global_comicvine_issue_mappings(id) ON DELETE SET NULL;

--
-- Name: global_comicvine_mapping_conflicts global_comicvine_conflict_series_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_mapping_conflicts
    ADD CONSTRAINT global_comicvine_conflict_series_fkey FOREIGN KEY (winning_series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL;

--
-- Name: global_comicvine_series_mappings global_comicvine_series_ext_identity_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.global_comicvine_series_mappings
    ADD CONSTRAINT global_comicvine_series_ext_identity_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE RESTRICT;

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
-- Name: issues issues_global_issue_mapping_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.issues
    ADD CONSTRAINT issues_global_issue_mapping_fkey FOREIGN KEY (global_issue_mapping_id) REFERENCES public.global_comicvine_issue_mappings(id) ON DELETE SET NULL;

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

ALTER TABLE ONLY public.reading_plan_dependencies
    ADD CONSTRAINT reading_plan_dependencies_dependency_id_fkey FOREIGN KEY (dependency_id) REFERENCES public.dependencies(id) ON DELETE CASCADE;

--
-- Name: reading_plan_dependencies reading_plan_dependencies_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_dependencies
    ADD CONSTRAINT reading_plan_dependencies_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_issues reading_plan_issues_issue_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT reading_plan_issues_issue_id_fkey FOREIGN KEY (issue_id) REFERENCES public.issues(id) ON DELETE CASCADE;

--
-- Name: reading_plan_issues reading_plan_issues_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_issues
    ADD CONSTRAINT reading_plan_issues_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_external_identity_id_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_release_sources reading_plan_release_sources_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_release_sources
    ADD CONSTRAINT reading_plan_release_sources_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: reading_plan_source_placements reading_plan_source_placements_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT reading_plan_source_placements_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: reading_plan_source_placements reading_plan_source_placements_plan_source_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_source_placements
    ADD CONSTRAINT reading_plan_source_placements_plan_source_id_fkey FOREIGN KEY (plan_source_id) REFERENCES public.reading_plan_sources(id) ON DELETE CASCADE;

--
-- Name: reading_plan_sources reading_plan_sources_cbl_source_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_cbl_source_list_id_fkey FOREIGN KEY (cbl_source_list_id) REFERENCES public.cbl_source_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_sources reading_plan_sources_custom_cbl_list_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_custom_cbl_list_id_fkey FOREIGN KEY (custom_cbl_list_id) REFERENCES public.custom_cbl_lists(id) ON DELETE SET NULL;

--
-- Name: reading_plan_sources reading_plan_sources_plan_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.reading_plan_sources
    ADD CONSTRAINT reading_plan_sources_plan_id_fkey FOREIGN KEY (plan_id) REFERENCES public.continuity_plans(id) ON DELETE CASCADE;

--
-- Name: recommendation_contexts fk_recommendation_contexts_event_id_events; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.recommendation_contexts
    ADD CONSTRAINT fk_recommendation_contexts_event_id_events FOREIGN KEY (event_id) REFERENCES public.events(id) ON DELETE CASCADE;

--
-- Name: revoked_tokens fk_revoked_tokens_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.revoked_tokens
    ADD CONSTRAINT fk_revoked_tokens_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: roll_tag_filters roll_tag_filters_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.roll_tag_filters
    ADD CONSTRAINT roll_tag_filters_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: sessions fk_sessions_pending_issue_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT fk_sessions_pending_issue_id FOREIGN KEY (pending_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: sessions sessions_pending_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_pending_thread_id_fkey FOREIGN KEY (pending_thread_id) REFERENCES public.threads(id) ON DELETE SET NULL;

--
-- Name: sessions sessions_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.sessions
    ADD CONSTRAINT sessions_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: snapshots snapshots_event_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots
    ADD CONSTRAINT snapshots_event_id_fkey FOREIGN KEY (event_id) REFERENCES public.events(id) ON DELETE CASCADE;

--
-- Name: snapshots snapshots_session_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.snapshots
    ADD CONSTRAINT snapshots_session_id_fkey FOREIGN KEY (session_id) REFERENCES public.sessions(id) ON DELETE CASCADE;

--
-- Name: tag_assignments tag_assignments_tag_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tag_assignments
    ADD CONSTRAINT tag_assignments_tag_id_fkey FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;

--
-- Name: tags tags_owner_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_owner_user_id_fkey FOREIGN KEY (owner_user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: taste_signals fk_taste_signal_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.taste_signals
    ADD CONSTRAINT fk_taste_signal_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: thread_external_series_mappings thread_external_series_mappings_external_identity_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT thread_external_series_mappings_external_identity_id_fkey FOREIGN KEY (external_identity_id) REFERENCES public.external_identities(id) ON DELETE CASCADE;

--
-- Name: thread_external_series_mappings thread_external_series_mappings_thread_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.thread_external_series_mappings
    ADD CONSTRAINT thread_external_series_mappings_thread_id_fkey FOREIGN KEY (thread_id) REFERENCES public.threads(id) ON DELETE CASCADE;

--
-- Name: threads fk_threads_frontier_same_thread; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_frontier_same_thread FOREIGN KEY (id, next_unread_issue_id) REFERENCES public.issues(thread_id, id) DEFERRABLE INITIALLY DEFERRED;

--
-- Name: threads fk_threads_next_unread_issue_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_next_unread_issue_id FOREIGN KEY (next_unread_issue_id) REFERENCES public.issues(id) ON DELETE SET NULL;

--
-- Name: threads fk_threads_queue_exclusion_group_id; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT fk_threads_queue_exclusion_group_id FOREIGN KEY (queue_exclusion_group_id) REFERENCES public.queue_exclusion_groups(id) ON DELETE SET NULL;

--
-- Name: threads threads_catalog_series_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_catalog_series_id_fkey FOREIGN KEY (catalog_series_id) REFERENCES public.catalog_series(id) ON DELETE SET NULL;

--
-- Name: threads threads_global_series_mapping_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_global_series_mapping_fkey FOREIGN KEY (global_series_mapping_id) REFERENCES public.global_comicvine_series_mappings(id) ON DELETE SET NULL;

--
-- Name: threads threads_user_id_fkey; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.threads
    ADD CONSTRAINT threads_user_id_fkey FOREIGN KEY (user_id) REFERENCES public.users(id);

--
-- Name: user_preferences fk_user_preferences_user_id_users; Type: FK CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.user_preferences
    ADD CONSTRAINT fk_user_preferences_user_id_users FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;

--
-- Name: archive_reader_history(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.archive_reader_history() RETURNS trigger
    LANGUAGE plpgsql SECURITY DEFINER
    AS $$
DECLARE
    old_data jsonb := to_jsonb(OLD);
    new_data jsonb;
    v_operation text := lower(TG_OP);
    v_reason text;
    v_user_id integer;
    v_thread_id integer;
    v_issue_id integer;
    v_issue_number character varying(50);
    v_event_type character varying(50);
    v_rating double precision;
    v_occurred_at timestamp with time zone;
BEGIN
    IF TG_OP = 'UPDATE' THEN
        new_data := to_jsonb(NEW);
    END IF;

    -- Receipt/context updates and other non-historical edits are not archived.
    -- Compare JSON values so this generic function never resolves a column
    -- that the current trigger table does not have.
    IF TG_TABLE_NAME = 'events' AND TG_OP = 'UPDATE' AND
       (old_data -> 'issue_id', old_data -> 'thread_id', old_data -> 'rating',
        old_data -> 'type', old_data -> 'issue_number', old_data -> 'user_id',
        old_data -> 'timestamp', old_data -> 'source_roll_event_id')
       IS NOT DISTINCT FROM
       (new_data -> 'issue_id', new_data -> 'thread_id', new_data -> 'rating',
        new_data -> 'type', new_data -> 'issue_number', new_data -> 'user_id',
        new_data -> 'timestamp', new_data -> 'source_roll_event_id')
    THEN
        RETURN NEW;
    END IF;

    v_user_id := (old_data ->> 'user_id')::integer;
    v_thread_id := (old_data ->> 'thread_id')::integer;
    v_issue_id := (old_data ->> 'issue_id')::integer;
    v_issue_number := old_data ->> 'issue_number';
    v_event_type := old_data ->> 'type';
    v_rating := (old_data ->> 'rating')::double precision;
    v_occurred_at := COALESCE(
        (old_data ->> 'timestamp')::timestamp with time zone,
        (old_data ->> 'read_at')::timestamp with time zone,
        (old_data ->> 'created_at')::timestamp with time zone,
        (old_data ->> 'updated_at')::timestamp with time zone,
        now());

    IF TG_TABLE_NAME = 'events' THEN
        v_reason := CASE
            WHEN TG_OP = 'DELETE' THEN 'event_deleted'
            WHEN OLD.issue_id IS DISTINCT FROM NEW.issue_id THEN 'event_issue_reassociated'
            WHEN OLD.thread_id IS DISTINCT FROM NEW.thread_id THEN 'event_thread_reassociated'
            WHEN OLD.rating IS DISTINCT FROM NEW.rating THEN 'event_rating_changed'
            WHEN OLD.type IS DISTINCT FROM NEW.type THEN 'event_type_changed'
            WHEN OLD.issue_number IS DISTINCT FROM NEW.issue_number THEN 'event_issue_number_cleared'
            WHEN OLD.source_roll_event_id IS DISTINCT FROM NEW.source_roll_event_id THEN 'event_provenance_changed'
            ELSE 'event_identity_changed'
        END;
    ELSIF TG_TABLE_NAME = 'issues' THEN
        v_reason := 'issue_deleted';
        v_issue_id := OLD.id;
        v_issue_number := OLD.issue_number;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.read_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'threads' THEN
        v_reason := 'thread_deleted';
        v_thread_id := OLD.id;
        v_issue_id := NULL;
        v_issue_number := NULL;
        v_event_type := NULL;
        v_rating := NULL;
        v_occurred_at := COALESCE(OLD.last_activity_at, OLD.created_at);
    ELSIF TG_TABLE_NAME = 'issue_external_identity_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'issue_identity_mapping_deleted'
            ELSE 'issue_identity_mapping_reassociated' END;
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'thread_external_series_mappings' THEN
        v_reason := CASE WHEN TG_OP = 'DELETE'
            THEN 'thread_series_mapping_deleted'
            ELSE 'thread_series_mapping_reassociated' END;
        v_thread_id := OLD.thread_id;
        v_occurred_at := OLD.updated_at;
    ELSIF TG_TABLE_NAME = 'issue_metadata_corrections' THEN
        v_reason := 'issue_metadata_correction_deleted';
        v_issue_id := OLD.issue_id;
        v_occurred_at := OLD.created_at;
    ELSIF TG_TABLE_NAME = 'issue_read_operation_items' THEN
        v_reason := 'issue_read_operation_item_deleted';
        v_issue_id := OLD.issue_id;
        v_thread_id := OLD.thread_id;
        v_issue_number := OLD.issue_number;
        v_occurred_at := now();
    ELSE
        v_reason := TG_TABLE_NAME || '_' || v_operation;
    END IF;

    -- Thread rows may already be gone during a cascade; keep the archive
    -- insert best-effort for this denormalized owner hint only.
    IF v_user_id IS NULL AND v_thread_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id FROM public.threads t WHERE t.id = v_thread_id;
    END IF;
    IF v_user_id IS NULL AND v_issue_id IS NOT NULL THEN
        SELECT t.user_id INTO v_user_id
        FROM public.issues i
        JOIN public.threads t ON t.id = i.thread_id
        WHERE i.id = v_issue_id;
    END IF;

    INSERT INTO public.reader_history_records (
        source_table, source_id, operation, reason, user_id, thread_id,
        issue_id, issue_number, event_type, rating, occurred_at, row_data
    ) VALUES (
        TG_TABLE_NAME, (old_data ->> 'id')::bigint, v_operation, v_reason,
        v_user_id, v_thread_id, v_issue_id, v_issue_number, v_event_type,
        v_rating, v_occurred_at, old_data
    );

    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END;
$$;

--
-- Name: assign_event_owner(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.assign_event_owner() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
        DECLARE inferred_owner integer;
        BEGIN
            IF TG_OP = 'INSERT' THEN
                -- Legacy writers do not yet pass user_id. Most direct Mark Read,
                -- issue, and queue events already have an owned thread/issue.
                -- Deletions with no surviving references pass user_id explicitly.
                IF NEW.session_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM sessions WHERE id = NEW.session_id;
                ELSIF NEW.thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.thread_id;
                ELSIF NEW.issue_id IS NOT NULL THEN
                    SELECT t.user_id INTO inferred_owner
                    FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id;
                ELSIF NEW.selected_thread_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM threads WHERE id = NEW.selected_thread_id;
                ELSIF NEW.source_roll_event_id IS NOT NULL THEN
                    SELECT user_id INTO inferred_owner
                    FROM events WHERE id = NEW.source_roll_event_id;
                END IF;
                IF inferred_owner IS NOT NULL AND NEW.user_id IS NOT NULL
                   AND NEW.user_id <> inferred_owner THEN
                    RAISE EXCEPTION 'event owner conflicts with owning reference'
                        USING ERRCODE = '23514';
                END IF;
                NEW.user_id := COALESCE(NEW.user_id, inferred_owner);
                IF NEW.user_id IS NULL THEN
                    RAISE EXCEPTION 'event requires an owner or an owned reference'
                        USING ERRCODE = '23502';
                END IF;
            ELSE
                -- Ownership is established on insert and never inferred or
                -- reassigned later. A session-cleanup SET NULL must not
                -- attribute a preserved historical row, and a recorded owner
                -- must never move to a different reader.
                IF NEW.user_id IS DISTINCT FROM OLD.user_id THEN
                    RAISE EXCEPTION 'event ownership is immutable'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            -- A compound event may carry several references. The first
            -- determines a missing owner, but *every* existing reference
            -- must agree with that owner to prevent cross-reader linkage.
            -- Unattributed historical rows stay outside owner projections.
            IF NEW.user_id IS NOT NULL THEN
                IF EXISTS (
                    SELECT 1 FROM sessions s
                    WHERE s.id = NEW.session_id AND s.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM issues i JOIN threads t ON t.id = i.thread_id
                    WHERE i.id = NEW.issue_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM threads t
                    WHERE t.id = NEW.selected_thread_id AND t.user_id <> NEW.user_id
                ) OR EXISTS (
                    SELECT 1 FROM events source
                    WHERE source.id = NEW.source_roll_event_id
                      AND source.user_id IS NOT NULL
                      AND source.user_id <> NEW.user_id
                ) THEN
                    RAISE EXCEPTION 'event references data owned by another user'
                        USING ERRCODE = '23514';
                END IF;
            END IF;
            RETURN NEW;
        END;
        $$;

--
-- Name: cached_comicvine_volume(json); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.cached_comicvine_volume(meta json) RETURNS text
    LANGUAGE sql IMMUTABLE STRICT
    AS $$
    SELECT CASE WHEN count(DISTINCT value) = 1 THEN min(value) END
    FROM (VALUES (meta #>> '{volume,id}'), (meta ->> 'volume_id'),
                 (meta #>> '{raw_provider_payload,volume,id}')) AS ids(value)
    WHERE value <> ''
$$;

--
-- Name: comicvine_issue_edition_key(text, text, integer, text); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.comicvine_issue_edition_key(publisher text, volume_name text, start_year integer, issue_number text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $$
DECLARE
    v text;
    n text;
BEGIN
    v := public.comicvine_volume_run_key(volume_name, start_year);
    n := public.normalize_comicvine_issue_label(issue_number);
    IF v = '' OR n = '' THEN RETURN NULL; END IF;
    RETURN 'issue-edition:' || public.normalize_comicvine_title(COALESCE(publisher, '')) || ':' || v || ':' || n;
END;
$$;

--
-- Name: comicvine_series_edition_key(text, text, integer); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.comicvine_series_edition_key(publisher text, volume_name text, start_year integer) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $$
DECLARE
    v text;
BEGIN
    v := public.comicvine_volume_run_key(volume_name, start_year);
    IF v = '' THEN RETURN NULL; END IF;
    RETURN 'series-edition:' || public.normalize_comicvine_title(COALESCE(publisher, '')) || ':' || v;
END;
$$;

--
-- Name: comicvine_volume_run_key(text, integer); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.comicvine_volume_run_key(volume_name text, start_year integer) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $_$
DECLARE
    base text;
    embedded integer := NULL;
    m text[];
BEGIN
    IF volume_name IS NULL THEN RETURN ''; END IF;
    base := regexp_replace(volume_name, '\s+', ' ', 'g');
    m := regexp_match(base, ' \(([0-9]{4})\)$');
    IF m IS NOT NULL THEN
        embedded := m[1]::integer;
        base := regexp_replace(base, ' \([0-9]{4}\)$', '');
    END IF;
    base := public.normalize_comicvine_title(base);
    IF base = '' THEN RETURN ''; END IF;
    IF start_year IS NOT NULL THEN
        RETURN base || '::y' || start_year;
    ELSIF embedded IS NOT NULL THEN
        RETURN base || '::y' || embedded;
    ELSE
        RETURN base;
    END IF;
END;
$_$;

--
-- Name: enforce_global_comicvine_identity_key(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.enforce_global_comicvine_identity_key() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
    v_derived text;
BEGIN
    SELECT 'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id
      INTO v_derived
      FROM public.external_identities ei
     WHERE ei.id = NEW.external_identity_id;
    IF v_derived IS NULL OR NEW.identity_key IS DISTINCT FROM v_derived THEN
        RAISE EXCEPTION
            'identity_key % is not the V13 derivation of external_identities id % (expected %)',
            NEW.identity_key, NEW.external_identity_id, COALESCE(v_derived, '<missing row>')
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

--
-- Name: normalize_comicvine_issue_label(text); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.normalize_comicvine_issue_label(value text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $_$
DECLARE
    simple text;
    n int;
    d int;
    a int;
    b int;
    r int;
    gcdv int;
    pos int;
    base_part text;
    suffix_part text;
    cleaned text;
    base_norm text;
    rest text;
BEGIN
    IF value IS NULL THEN RETURN ''; END IF;
    simple := lower(trim(value));
    simple := regexp_replace(simple, '^#+', '');
    simple := regexp_replace(simple, '\s+', ' ', 'g');
    simple := trim(simple);
    IF simple = '' THEN RETURN ''; END IF;

    -- unicode fractions
    simple := replace(simple, chr(189), '1/2');
    simple := replace(simple, chr(188), '1/4');
    simple := replace(simple, chr(190), '3/4');

    -- fraction
    IF simple ~ '^[0-9]+\s*/\s*[0-9]+$' THEN
        n := NULLIF(regexp_replace(split_part(simple, '/', 1), '\s', '', 'g'), '')::int;
        d := NULLIF(regexp_replace(split_part(simple, '/', 2), '\s', '', 'g'), '')::int;
        IF n IS NOT NULL AND d IS NOT NULL AND d <> 0 THEN
            a := n; b := d;
            WHILE b <> 0 LOOP r := a % b; a := b; b := r; END LOOP;
            gcdv := a;
            IF gcdv = 0 THEN gcdv := 1; END IF;
            RETURN (n / gcdv)::text || '/' || (d / gcdv)::text;
        END IF;
    END IF;

    -- point-one
    pos := strpos(simple, '.');
    IF pos > 0 THEN
        base_part := substr(simple, 1, pos - 1);
        suffix_part := substr(simple, pos + 1);
        IF base_part ~ '^[0-9,]+$' AND suffix_part <> '' THEN
            cleaned := regexp_replace(lower(suffix_part), '[^a-z0-9]', '', 'g');
            IF cleaned <> '' AND cleaned !~ '^[0-9]+$' THEN
                base_norm := public.normalize_comicvine_number(base_part);
                IF base_norm IS NOT NULL THEN
                    RETURN base_norm || '.' || upper(cleaned);
                END IF;
            END IF;
        END IF;
    END IF;

    -- numeric
    base_norm := public.normalize_comicvine_number(simple);
    IF base_norm IS NOT NULL THEN
        RETURN base_norm;
    END IF;

    -- annual prefix
    IF simple LIKE 'annual%' THEN
        rest := trim(substr(simple, 7));
        rest := regexp_replace(rest, '^[#\-:\s]+', '');
        rest := trim(rest);
        IF rest = '' THEN RETURN 'annual'; END IF;
        base_norm := public.normalize_comicvine_number(rest);
        IF base_norm IS NOT NULL THEN RETURN 'annual ' || base_norm; END IF;
        cleaned := regexp_replace(rest, '[^a-z0-9]', '', 'g');
        IF cleaned = '' THEN RETURN 'annual'; END IF;
        RETURN 'annual ' || upper(cleaned);
    END IF;

    -- special prefix
    IF simple LIKE 'special%' THEN
        rest := trim(substr(simple, 8));
        rest := regexp_replace(rest, '^[#\-:\s]+', '');
        rest := trim(rest);
        IF rest = '' THEN RETURN 'special'; END IF;
        base_norm := public.normalize_comicvine_number(rest);
        IF base_norm IS NOT NULL THEN RETURN 'special ' || base_norm; END IF;
        cleaned := regexp_replace(rest, '[^a-z0-9]', '', 'g');
        IF cleaned = '' THEN RETURN 'special'; END IF;
        RETURN 'special ' || upper(cleaned);
    END IF;

    RETURN simple;
END;
$_$;

--
-- Name: normalize_comicvine_number(text); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.normalize_comicvine_number(value text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $_$
DECLARE
    s text;
    groups text[];
    i int;
    valid boolean := true;
    a text;
    b text;
BEGIN
    IF value IS NULL THEN RETURN NULL; END IF;
    s := lower(trim(value));
    s := regexp_replace(s, '\s+', '', 'g');
    IF s = '' THEN RETURN NULL; END IF;
    IF position(',' in s) > 0 THEN
        groups := string_to_array(s, ',');
        IF array_length(groups, 1) IS NULL OR array_length(groups, 1) < 2 THEN
            RETURN NULL;
        END IF;
        IF length(groups[1]) < 1 OR length(groups[1]) > 3 THEN valid := false; END IF;
        FOR i IN 1..length(groups[1]) LOOP
            IF substr(groups[1], i, 1) !~ '[0-9]' THEN valid := false; END IF;
        END LOOP;
        FOR i IN 2..array_length(groups, 1) LOOP
            IF length(groups[i]) <> 3 THEN valid := false; END IF;
            FOR j IN 1..3 LOOP
                IF substr(groups[i], j, 1) !~ '[0-9]' THEN valid := false; END IF;
            END LOOP;
        END LOOP;
        IF NOT valid THEN RETURN NULL; END IF;
        s := array_to_string(groups, '');
    END IF;
    IF s ~ '^[0-9]+$' THEN
        s := ltrim(s, '0');
        IF s = '' THEN s := '0'; END IF;
        RETURN s;
    END IF;
    IF s ~ '^[0-9]+\.[0-9]+$' THEN
        a := split_part(s, '.', 1);
        b := split_part(s, '.', 2);
        a := ltrim(a, '0');
        IF a = '' THEN a := '0'; END IF;
        b := rtrim(b, '0');
        IF b = '' THEN RETURN a; END IF;
        RETURN a || '.' || b;
    END IF;
    RETURN NULL;
END;
$_$;

--
-- Name: normalize_comicvine_title(text); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.normalize_comicvine_title(value text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE
    AS $$
DECLARE
    lowered text;
    tokens text[];
    out_tokens text[] := '{}';
    i int;
    j int;
    run text := '';
    run_len int := 0;
BEGIN
    IF value IS NULL THEN RETURN ''; END IF;
    lowered := lower(regexp_replace(value, '&', ' and ', 'g'));
    lowered := regexp_replace(lowered, '[^[:alnum:]]+', ' ', 'g');
    lowered := regexp_replace(lowered, '\s+', ' ', 'g');
    lowered := trim(lowered);
    IF lowered = '' THEN RETURN ''; END IF;
    tokens := regexp_split_to_array(lowered, ' ');
    i := 1;
    WHILE i <= coalesce(array_length(tokens, 1), 0) LOOP
        IF length(tokens[i]) = 1 THEN
            j := i;
            run := '';
            run_len := 0;
            WHILE j <= coalesce(array_length(tokens, 1), 0) AND length(tokens[j]) = 1 LOOP
                run := run || tokens[j];
                run_len := run_len + 1;
                j := j + 1;
            END LOOP;
            IF run_len >= 2 THEN
                out_tokens := array_append(out_tokens, run);
            ELSE
                out_tokens := array_append(out_tokens, tokens[i]);
            END IF;
            i := j;
        ELSE
            out_tokens := array_append(out_tokens, tokens[i]);
            i := i + 1;
        END IF;
    END LOOP;
    RETURN array_to_string(out_tokens, ' ');
END;
$$;

--
-- Name: prevent_global_cbl_personal_state_snapshot_mutation(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    RAISE EXCEPTION 'global_cbl_personal_state_snapshots are immutable';
END;
$$;

--
-- Name: reader_history_records_immutable(); Type: FUNCTION; Schema: public; Owner: -
--

CREATE FUNCTION public.reader_history_records_immutable() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF current_setting('comic_pile.reader_history_maintenance', true) = 'on' THEN
        RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
    END IF;
    RAISE EXCEPTION
        'reader_history_records is append-only; the schema owner must set comic_pile.reader_history_maintenance=on for an intentional retention migration'
        USING ERRCODE = 'restrict_violation';
END;
$$;

--
-- Name: idx_issue_duplicate_reconciliations_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_issue_duplicate_reconciliations_user ON public.issue_duplicate_reconciliations USING btree (user_id, applied_at DESC);

--
-- Name: idx_issues_merged_into_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX idx_issues_merged_into_issue_id ON public.issues USING btree (merged_into_issue_id) WHERE (merged_into_issue_id IS NOT NULL);

--
-- Name: ix_catalog_commit_receipt_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_commit_receipt_created_at ON public.catalog_commit_receipts USING btree (created_at);

--
-- Name: ix_catalog_commit_receipt_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_commit_receipt_user_id ON public.catalog_commit_receipts USING btree (user_id);

--
-- Name: ix_catalog_issues_catalog_series; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_issues_catalog_series ON public.catalog_issues USING btree (catalog_series_id);

--
-- Name: ix_catalog_issues_external_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_issues_external_identity ON public.catalog_issues USING btree (canonical_external_identity_id);

--
-- Name: ix_catalog_series_external_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_catalog_series_external_identity ON public.catalog_series USING btree (canonical_external_identity_id);

--
-- Name: ix_cbl_adoption_receipt_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_adoption_receipt_plan_id ON public.cbl_adoption_receipts USING btree (plan_id);

--
-- Name: ix_cbl_replacement_snapshot_lookup; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_replacement_snapshot_lookup ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, id DESC);

--
-- Name: ix_cbl_source_entry_issue_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_issue_identity ON public.cbl_source_entries USING btree (external_issue_identity_id);

--
-- Name: ix_cbl_source_entry_list_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_list_id ON public.cbl_source_entries USING btree (list_id);

--
-- Name: ix_cbl_source_entry_series_identity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_entry_series_identity ON public.cbl_source_entries USING btree (external_series_identity_id);

--
-- Name: ix_cbl_source_list_active_path; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_active_path ON public.cbl_source_lists USING btree (active, source_path text_pattern_ops);

--
-- Name: ix_cbl_source_list_name_trgm; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_name_trgm ON public.cbl_source_lists USING gin (name public.gin_trgm_ops);

--
-- Name: ix_cbl_source_list_source_active; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_source_active ON public.cbl_source_lists USING btree (source_id, active);

--
-- Name: ix_cbl_source_list_source_path_trgm; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cbl_source_list_source_path_trgm ON public.cbl_source_lists USING gin (source_path public.gin_trgm_ops);

--
-- Name: ix_collection_exclusions_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_collection_exclusions_user_id ON public.collection_exclusions USING btree (user_id);

--
-- Name: ix_continuity_plans_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_plans_user_id ON public.continuity_plans USING btree (user_id);

--
-- Name: ix_continuity_rule_selected_members_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rule_selected_members_issue_id ON public.continuity_rule_selected_members USING btree (issue_id);

--
-- Name: ix_continuity_rule_selected_members_rule_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rule_selected_members_rule_id ON public.continuity_rule_selected_members USING btree (rule_id);

--
-- Name: ix_continuity_rules_source; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_source ON public.continuity_rules USING btree (user_id, source_type, source_id);

--
-- Name: ix_continuity_rules_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_target ON public.continuity_rules USING btree (user_id, target_type, target_id);

--
-- Name: ix_continuity_rules_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_continuity_rules_user_id ON public.continuity_rules USING btree (user_id);

--
-- Name: ix_custom_cbl_entries_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_entries_issue ON public.custom_cbl_entries USING btree (issue_id);

--
-- Name: ix_custom_cbl_entries_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_entries_list ON public.custom_cbl_entries USING btree (list_id);

--
-- Name: ix_custom_cbl_lists_user_updated; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_lists_user_updated ON public.custom_cbl_lists USING btree (user_id, updated_at);

--
-- Name: ix_custom_cbl_overlap_decisions_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_overlap_decisions_list ON public.custom_cbl_overlap_decisions USING btree (list_id);

--
-- Name: ix_custom_cbl_overlap_decisions_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_overlap_decisions_user ON public.custom_cbl_overlap_decisions USING btree (user_id);

--
-- Name: ix_custom_cbl_source_link_source_list; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_custom_cbl_source_link_source_list ON public.custom_cbl_source_links USING btree (cbl_source_list_id);

--
-- Name: ix_cv_issue_edition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cv_issue_edition ON public.global_comicvine_issue_mappings USING btree (edition_key);

--
-- Name: ix_cv_series_edition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_cv_series_edition ON public.global_comicvine_series_mappings USING btree (edition_key);

--
-- Name: ix_delivery_record_source; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_delivery_record_source ON public.delivery_records USING btree (source_repository);

--
-- Name: ix_delivery_record_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_delivery_record_target ON public.delivery_records USING btree (target_repository);

--
-- Name: ix_dependencies_target_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependencies_target_issue_id ON public.dependencies USING btree (target_issue_id);

--
-- Name: ix_dependency_group_memberships_group_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_group_id ON public.dependency_group_memberships USING btree (group_id);

--
-- Name: ix_dependency_group_memberships_group_order; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_group_order ON public.dependency_group_memberships USING btree (group_id, sequence_order);

--
-- Name: ix_dependency_group_memberships_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_issue_id ON public.dependency_group_memberships USING btree (issue_id);

--
-- Name: ix_dependency_group_memberships_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_group_memberships_thread_id ON public.dependency_group_memberships USING btree (thread_id);

--
-- Name: ix_dependency_groups_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_dependency_groups_user_id ON public.dependency_groups USING btree (user_id);

--
-- Name: ix_event_session_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_id ON public.events USING btree (session_id);

--
-- Name: ix_event_session_latest_action; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_latest_action ON public.events USING btree (session_id, "timestamp" DESC, id DESC);

--
-- Name: ix_event_session_type_die_after; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_type_die_after ON public.events USING btree (session_id, type, die_after);

--
-- Name: ix_event_session_type_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_session_type_timestamp ON public.events USING btree (session_id, type, "timestamp");

--
-- Name: ix_event_source_roll_event_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_source_roll_event_id ON public.events USING btree (source_roll_event_id);

--
-- Name: ix_event_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_timestamp ON public.events USING btree ("timestamp");

--
-- Name: ix_event_type_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_type_issue_id ON public.events USING btree (type, issue_id);

--
-- Name: ix_event_user_timestamp_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_event_user_timestamp_id ON public.events USING btree (user_id, "timestamp" DESC, id DESC);

--
-- Name: ix_events_user_dice_command_key; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX ix_events_user_dice_command_key ON public.events USING btree (user_id, ((context ->> 'dice_command_key'::text))) WHERE ((context ->> 'dice_command_key'::text) IS NOT NULL);

--
-- Name: ix_external_identity_metadata_jsonb_path; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_external_identity_metadata_jsonb_path ON public.external_identities USING gin (((metadata_json)::jsonb) jsonb_path_ops);

--
-- Name: ix_external_identity_provider_type; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_external_identity_provider_type ON public.external_identities USING btree (provider, entity_type);

--
-- Name: ix_failed_login_ip_time; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_failed_login_ip_time ON public.failed_login_attempts USING btree (ip_address, attempted_at);

--
-- Name: ix_failed_login_username_time; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_failed_login_username_time ON public.failed_login_attempts USING btree (username, attempted_at);

--
-- Name: ix_global_cbl_definition_adoptions_definition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_definition_adoptions_definition ON public.global_cbl_definition_adoptions USING btree (definition_id);

--
-- Name: ix_global_cbl_definition_adoptions_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_definition_adoptions_user ON public.global_cbl_definition_adoptions USING btree (user_id);

--
-- Name: ix_global_cbl_definition_entries_definition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_definition_entries_definition ON public.global_cbl_definition_entries USING btree (definition_id, "position");

--
-- Name: ix_global_cbl_definition_unresolved_definition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_definition_unresolved_definition ON public.global_cbl_definition_unresolved_references USING btree (definition_id, "position");

--
-- Name: ix_global_cbl_migration_snapshots_definition_key; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_migration_snapshots_definition_key ON public.global_cbl_migration_snapshots USING btree (definition_key);

--
-- Name: ix_global_cbl_personal_state_snapshots_definition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_personal_state_snapshots_definition ON public.global_cbl_personal_state_snapshots USING btree (definition_id);

--
-- Name: ix_global_cbl_personal_state_snapshots_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_cbl_personal_state_snapshots_user ON public.global_cbl_personal_state_snapshots USING btree (user_id);

--
-- Name: ix_global_comicvine_issue_mappings_publisher_volume; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_comicvine_issue_mappings_publisher_volume ON public.global_comicvine_issue_mappings USING btree (publisher_key, volume_key);

--
-- Name: ix_global_comicvine_issue_mappings_series; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_comicvine_issue_mappings_series ON public.global_comicvine_issue_mappings USING btree (series_mapping_id);

--
-- Name: ix_global_comicvine_mapping_conflicts_edition; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_comicvine_mapping_conflicts_edition ON public.global_comicvine_mapping_conflicts USING btree (mapping_kind, edition_key);

--
-- Name: ix_global_comicvine_series_mappings_publisher_volume; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_global_comicvine_series_mappings_publisher_volume ON public.global_comicvine_series_mappings USING btree (publisher_key, volume_key);

--
-- Name: ix_issue_catalog_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_catalog_issue ON public.issues USING btree (catalog_issue_id);

--
-- Name: ix_issue_external_identity_external_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_external_identity_external_id ON public.issue_external_identity_mappings USING btree (external_identity_id);

--
-- Name: ix_issue_external_identity_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_external_identity_issue_id ON public.issue_external_identity_mappings USING btree (issue_id);

--
-- Name: ix_issue_metadata_correction_created_by; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_metadata_correction_created_by ON public.issue_metadata_corrections USING btree (created_by);

--
-- Name: ix_issue_metadata_correction_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_metadata_correction_issue_id ON public.issue_metadata_corrections USING btree (issue_id);

--
-- Name: ix_issue_read_operation_items_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operation_items_issue_id ON public.issue_read_operation_items USING btree (issue_id);

--
-- Name: ix_issue_read_operation_items_operation_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operation_items_operation_id ON public.issue_read_operation_items USING btree (operation_id);

--
-- Name: ix_issue_read_operations_user_created; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_read_operations_user_created ON public.issue_read_operations USING btree (user_id, created_at DESC, id DESC);

--
-- Name: ix_issue_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_thread_id ON public.issues USING btree (thread_id);

--
-- Name: ix_issue_thread_is_read; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issue_thread_is_read ON public.issues USING btree (thread_id, status);

--
-- Name: ix_issues_global_issue_mapping; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_issues_global_issue_mapping ON public.issues USING btree (global_issue_mapping_id);

--
-- Name: ix_password_reset_tokens_expires_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_password_reset_tokens_expires_at ON public.password_reset_tokens USING btree (expires_at);

--
-- Name: ix_password_reset_tokens_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_password_reset_tokens_user_id ON public.password_reset_tokens USING btree (user_id);

--
-- Name: ix_perf_metric_timestamp; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metric_timestamp ON public.performance_metrics USING btree ("timestamp");

--
-- Name: ix_perf_metric_type_cold; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metric_type_cold ON public.performance_metrics USING btree (metric_type, cold);

--
-- Name: ix_perf_metrics_cold; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_cold ON public.performance_metrics USING btree (cold);

--
-- Name: ix_perf_metrics_deployment_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_deployment_id ON public.performance_metrics USING btree (deployment_id);

--
-- Name: ix_perf_metrics_metric_type; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_perf_metrics_metric_type ON public.performance_metrics USING btree (metric_type);

--
-- Name: ix_queue_exclusion_groups_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_queue_exclusion_groups_user_id ON public.queue_exclusion_groups USING btree (user_id);

--
-- Name: ix_reader_history_records_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reader_history_records_issue ON public.reader_history_records USING btree (issue_id, occurred_at DESC) WHERE (issue_id IS NOT NULL);

--
-- Name: ix_reader_history_records_source; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reader_history_records_source ON public.reader_history_records USING btree (source_table, source_id);

--
-- Name: ix_reader_history_records_thread; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reader_history_records_thread ON public.reader_history_records USING btree (thread_id, occurred_at DESC) WHERE (thread_id IS NOT NULL);

--
-- Name: ix_reader_history_records_user; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reader_history_records_user ON public.reader_history_records USING btree (user_id, recorded_at DESC);

--
-- Name: ix_reading_plan_dependencies_dependency_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_dependencies_dependency_id ON public.reading_plan_dependencies USING btree (dependency_id);

--
-- Name: ix_reading_plan_issues_issue_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_issues_issue_id ON public.reading_plan_issues USING btree (issue_id);

--
-- Name: ix_reading_plan_issues_plan_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_issues_plan_issue ON public.reading_plan_issues USING btree (plan_id, issue_id);

--
-- Name: ix_reading_plan_source_placements_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_source_placements_plan_id ON public.reading_plan_source_placements USING btree (plan_id);

--
-- Name: ix_reading_plan_source_placements_source_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_source_placements_source_id ON public.reading_plan_source_placements USING btree (plan_source_id);

--
-- Name: ix_reading_plan_sources_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_reading_plan_sources_plan_id ON public.reading_plan_sources USING btree (plan_id);

--
-- Name: ix_recommendation_contexts_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_recommendation_contexts_created_at ON public.recommendation_contexts USING btree (created_at);

--
-- Name: ix_recommendation_contexts_intent; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_recommendation_contexts_intent ON public.recommendation_contexts USING btree (intent);

--
-- Name: ix_release_published_order; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_published_order ON public.releases USING btree (status, visibility, released_at, sort_order, id);

--
-- Name: ix_release_sources_custom_cbl_list_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_custom_cbl_list_id ON public.reading_plan_release_sources USING btree (custom_cbl_list_id);

--
-- Name: ix_release_sources_enabled; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_enabled ON public.reading_plan_release_sources USING btree (enabled);

--
-- Name: ix_release_sources_plan_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_plan_id ON public.reading_plan_release_sources USING btree (plan_id);

--
-- Name: ix_release_sources_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_release_sources_thread_id ON public.reading_plan_release_sources USING btree (thread_id);

--
-- Name: ix_revoked_tokens_expires_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_revoked_tokens_expires_at ON public.revoked_tokens USING btree (expires_at);

--
-- Name: ix_revoked_tokens_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_revoked_tokens_user_id ON public.revoked_tokens USING btree (user_id);

--
-- Name: ix_session_ended_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_ended_at ON public.sessions USING btree (ended_at);

--
-- Name: ix_session_started_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_started_at ON public.sessions USING btree (started_at);

--
-- Name: ix_session_user_ended_started; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_session_user_ended_started ON public.sessions USING btree (user_id, ended_at, started_at);

--
-- Name: ix_snapshot_created_at; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_created_at ON public.snapshots USING btree (created_at);

--
-- Name: ix_snapshot_event_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_event_id ON public.snapshots USING btree (event_id);

--
-- Name: ix_snapshot_session_delta_lookup; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_session_delta_lookup ON public.snapshots USING btree (session_id, snapshot_kind, schema_version, created_at, id);

--
-- Name: ix_snapshot_session_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_snapshot_session_id ON public.snapshots USING btree (session_id);

--
-- Name: ix_tag_assignments_tag_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tag_assignments_tag_id ON public.tag_assignments USING btree (tag_id);

--
-- Name: ix_tag_assignments_target; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tag_assignments_target ON public.tag_assignments USING btree (target_type, target_id);

--
-- Name: ix_tags_normalized_name; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_normalized_name ON public.tags USING btree (normalized_name);

--
-- Name: ix_tags_owner_user_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_owner_user_id ON public.tags USING btree (owner_user_id);

--
-- Name: ix_tags_scope; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_tags_scope ON public.tags USING btree (scope);

--
-- Name: ix_taste_signal_user_verdict; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_taste_signal_user_verdict ON public.taste_signals USING btree (user_id, user_verdict);

--
-- Name: ix_thread_catalog_series; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_catalog_series ON public.threads USING btree (catalog_series_id);

--
-- Name: ix_thread_external_series_external_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_external_series_external_id ON public.thread_external_series_mappings USING btree (external_identity_id);

--
-- Name: ix_thread_external_series_thread_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_external_series_thread_id ON public.thread_external_series_mappings USING btree (thread_id);

--
-- Name: ix_thread_last_activity; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_last_activity ON public.threads USING btree (last_activity_at);

--
-- Name: ix_thread_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_position ON public.threads USING btree (queue_position);

--
-- Name: ix_thread_status; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_status ON public.threads USING btree (status);

--
-- Name: ix_thread_user_active_queue_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_active_queue_position ON public.threads USING btree (user_id, is_blocked, queue_position, id) WHERE ((status)::text = 'active'::text);

--
-- Name: ix_thread_user_completed_created_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_completed_created_id ON public.threads USING btree (user_id, created_at, id) WHERE ((status)::text = 'completed'::text);

--
-- Name: ix_thread_user_completed_title_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_completed_title_id ON public.threads USING btree (user_id, title, id) WHERE ((status)::text = 'completed'::text);

--
-- Name: ix_thread_user_status_blocked_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_status_blocked_position ON public.threads USING btree (user_id, status, is_blocked, queue_position);

--
-- Name: ix_thread_user_status_position; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_thread_user_status_position ON public.threads USING btree (user_id, status, queue_position);

--
-- Name: ix_threads_global_series_mapping; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_threads_global_series_mapping ON public.threads USING btree (global_series_mapping_id);

--
-- Name: ix_threads_queue_exclusion_group_id; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX ix_threads_queue_exclusion_group_id ON public.threads USING btree (queue_exclusion_group_id);

--
-- Name: uq_cbl_replacement_idempotency; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_cbl_replacement_idempotency ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, idempotency_key) WHERE (idempotency_key IS NOT NULL);

--
-- Name: uq_cbl_replacement_undo_idempotency; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_cbl_replacement_undo_idempotency ON public.custom_cbl_replacement_snapshots USING btree (user_id, list_id, undo_idempotency_key) WHERE (undo_idempotency_key IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_issue; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_issue ON public.collection_exclusions USING btree (user_id, issue_id) WHERE (issue_id IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_thread; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_thread ON public.collection_exclusions USING btree (user_id, thread_id) WHERE (thread_id IS NOT NULL);

--
-- Name: uq_collection_exclusion_owner_volume; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_collection_exclusion_owner_volume ON public.collection_exclusions USING btree (user_id, provider, external_volume_id) WHERE (external_volume_id IS NOT NULL);

--
-- Name: uq_tag_assignments_target; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tag_assignments_target ON public.tag_assignments USING btree (tag_id, target_type, target_id);

--
-- Name: uq_tags_global_names; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tags_global_names ON public.tags USING btree (normalized_name) WHERE ((scope)::text = 'global'::text);

--
-- Name: uq_tags_private_names; Type: INDEX; Schema: public; Owner: -
--

CREATE UNIQUE INDEX uq_tags_private_names ON public.tags USING btree (owner_user_id, normalized_name) WHERE ((scope)::text = 'private'::text);

--
--




--
-- Name: public; Type: SCHEMA; Schema: -; Owner: -
--

CREATE SCHEMA public;

--
-- Name: catalog_commit_receipts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_commit_receipts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: catalog_issues_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_issues_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: catalog_series_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.catalog_series_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_adoption_receipts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_adoption_receipts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_source_entries_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_source_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_source_lists_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_source_lists_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: cbl_sources_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.cbl_sources_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: collection_exclusions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.collection_exclusions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_plans_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_plans_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_rule_selected_members_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_rule_selected_members_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: continuity_rules_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.continuity_rules_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_entries_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_lists_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_lists_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_overlap_decisions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_overlap_decisions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_replacement_snapshots_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_replacement_snapshots_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: custom_cbl_source_links_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.custom_cbl_source_links_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: delivery_records_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.delivery_records_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependencies_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependencies_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependency_group_memberships_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependency_group_memberships_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: dependency_groups_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.dependency_groups_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: events_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.events_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: external_identities_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.external_identities_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: failed_login_attempts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.failed_login_attempts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definition_adoptions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definition_adoptions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definition_conflicts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definition_conflicts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definition_entries_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definition_entries_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definition_source_links_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definition_source_links_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definition_unresolved_references_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definition_unresolved_references_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_definitions_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_definitions_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_migration_snapshots_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_migration_snapshots_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_cbl_personal_state_snapshots_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_cbl_personal_state_snapshots_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_comicvine_issue_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_comicvine_issue_mappings_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_comicvine_mapping_conflicts_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_comicvine_mapping_conflicts_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: global_comicvine_series_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.global_comicvine_series_mappings_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_duplicate_reconciliations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_duplicate_reconciliations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_external_identity_mappings_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_external_identity_mappings_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_metadata_corrections_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_metadata_corrections_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_read_operation_items_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_read_operation_items_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issue_read_operations_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.issue_read_operations_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;

--
-- Name: issues_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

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
-- Name: reader_history_records_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.reader_history_records_id_seq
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
-- Name: global_cbl_definition_adoptions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definition_adoptions_id_seq OWNED BY public.global_cbl_definition_adoptions.id;

--
-- Name: global_cbl_definition_conflicts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definition_conflicts_id_seq OWNED BY public.global_cbl_definition_conflicts.id;

--
-- Name: global_cbl_definition_entries_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definition_entries_id_seq OWNED BY public.global_cbl_definition_entries.id;

--
-- Name: global_cbl_definition_source_links_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definition_source_links_id_seq OWNED BY public.global_cbl_definition_source_links.id;

--
-- Name: global_cbl_definition_unresolved_references_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definition_unresolved_references_id_seq OWNED BY public.global_cbl_definition_unresolved_references.id;

--
-- Name: global_cbl_definitions_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_definitions_id_seq OWNED BY public.global_cbl_definitions.id;

--
-- Name: global_cbl_migration_snapshots_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_migration_snapshots_id_seq OWNED BY public.global_cbl_migration_snapshots.id;

--
-- Name: global_cbl_personal_state_snapshots_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_cbl_personal_state_snapshots_id_seq OWNED BY public.global_cbl_personal_state_snapshots.id;

--
-- Name: global_comicvine_issue_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_comicvine_issue_mappings_id_seq OWNED BY public.global_comicvine_issue_mappings.id;

--
-- Name: global_comicvine_mapping_conflicts_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_comicvine_mapping_conflicts_id_seq OWNED BY public.global_comicvine_mapping_conflicts.id;

--
-- Name: global_comicvine_series_mappings_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.global_comicvine_series_mappings_id_seq OWNED BY public.global_comicvine_series_mappings.id;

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
-- Name: reader_history_records_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.reader_history_records_id_seq OWNED BY public.reader_history_records.id;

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
    origin_thread_id integer,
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
-- Name: global_cbl_definition_adoptions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definition_adoptions (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    user_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    adopted_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: global_cbl_definition_conflicts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definition_conflicts (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    losing_custom_cbl_list_id integer NOT NULL,
    winning_custom_cbl_list_id integer NOT NULL,
    reason text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: global_cbl_definition_entries; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definition_entries (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    "position" integer NOT NULL,
    issue_id integer,
    external_issue_identity_id integer,
    is_checkpoint boolean DEFAULT false NOT NULL,
    checkpoint_target_issue_ids json DEFAULT '[]'::json NOT NULL,
    gate character varying(14) DEFAULT 'none'::character varying NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_global_cbl_definition_entries_gate CHECK (((gate)::text = ANY (ARRAY[('none'::character varying)::text, ('hold'::character varying)::text, ('after_previous'::character varying)::text])))
);

--
-- Name: global_cbl_definition_source_links; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definition_source_links (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    cbl_source_list_id integer NOT NULL,
    source_revision_sha character varying(64) NOT NULL,
    source_content_hash character varying(64) NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: global_cbl_definition_unresolved_references; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definition_unresolved_references (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    custom_cbl_list_id integer,
    "position" integer NOT NULL,
    external_issue_identity_id integer,
    external_series_identity_id integer,
    series_name text,
    issue_number text,
    volume_year integer,
    publication_year integer,
    evidence_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: global_cbl_definitions; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_definitions (
    id integer NOT NULL,
    definition_key text NOT NULL,
    name character varying(200) NOT NULL,
    description text,
    mode character varying(6) DEFAULT 'loose'::character varying NOT NULL,
    authority_user_id integer NOT NULL,
    authority_custom_cbl_list_id integer,
    source_cbl_source_list_id integer,
    source_revision_sha character varying(64),
    source_content_hash character varying(64),
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_global_cbl_definitions_mode CHECK (((mode)::text = ANY (ARRAY[('strict'::character varying)::text, ('loose'::character varying)::text])))
);

--
-- Name: global_cbl_migration_snapshots; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_migration_snapshots (
    id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    user_id integer NOT NULL,
    definition_key text NOT NULL,
    snapshot_json jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

--
-- Name: global_cbl_personal_state_snapshots; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_cbl_personal_state_snapshots (
    id integer NOT NULL,
    definition_id integer NOT NULL,
    adoption_id integer NOT NULL,
    user_id integer NOT NULL,
    custom_cbl_list_id integer NOT NULL,
    definition_key text NOT NULL,
    captured_at timestamp with time zone DEFAULT now() NOT NULL,
    definition_identity_sequence jsonb DEFAULT '[]'::jsonb NOT NULL,
    personal_state_json jsonb DEFAULT '[]'::jsonb NOT NULL
);

--
-- Name: global_comicvine_issue_mappings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_comicvine_issue_mappings (
    id integer NOT NULL,
    identity_key text NOT NULL,
    external_identity_id integer NOT NULL,
    edition_key text NOT NULL,
    series_mapping_id integer,
    publisher_key text NOT NULL,
    volume_key text NOT NULL,
    issue_number_key text NOT NULL,
    status character varying(20) DEFAULT 'candidate'::character varying NOT NULL,
    provenance_source character varying(100),
    confidence double precision,
    evidence_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_global_comicvine_issue_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision)))),
    CONSTRAINT ck_global_comicvine_issue_status CHECK (((status)::text = ANY (ARRAY[('unresolved'::character varying)::text, ('candidate'::character varying)::text, ('confirmed'::character varying)::text, ('rejected'::character varying)::text, ('deferred'::character varying)::text])))
);

--
-- Name: global_comicvine_mapping_conflicts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_comicvine_mapping_conflicts (
    id integer NOT NULL,
    mapping_kind character varying(10) NOT NULL,
    edition_key text NOT NULL,
    winning_series_mapping_id integer,
    winning_issue_mapping_id integer,
    competing_identity_key text NOT NULL,
    competing_external_identity_id integer NOT NULL,
    reason text NOT NULL,
    evidence_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    resolved_at timestamp with time zone,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_global_comicvine_conflict_kind CHECK (((mapping_kind)::text = ANY (ARRAY[('series'::character varying)::text, ('issue'::character varying)::text]))),
    CONSTRAINT ck_global_comicvine_conflict_winner CHECK (((((mapping_kind)::text = 'series'::text) AND (winning_issue_mapping_id IS NULL)) OR (((mapping_kind)::text = 'issue'::text) AND (winning_series_mapping_id IS NULL))))
);

--
-- Name: global_comicvine_series_mappings; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.global_comicvine_series_mappings (
    id integer NOT NULL,
    identity_key text NOT NULL,
    external_identity_id integer NOT NULL,
    edition_key text NOT NULL,
    publisher_key text NOT NULL,
    volume_key text NOT NULL,
    status character varying(20) DEFAULT 'candidate'::character varying NOT NULL,
    provenance_source character varying(100),
    confidence double precision,
    evidence_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_global_comicvine_series_confidence CHECK (((confidence IS NULL) OR ((confidence >= (0)::double precision) AND (confidence <= (1)::double precision)))),
    CONSTRAINT ck_global_comicvine_series_status CHECK (((status)::text = ANY (ARRAY[('unresolved'::character varying)::text, ('candidate'::character varying)::text, ('confirmed'::character varying)::text, ('rejected'::character varying)::text, ('deferred'::character varying)::text])))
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
    issue_number_alias character varying(50),
    global_issue_mapping_id integer,
    on_sale_date date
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
-- Name: reader_history_records; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.reader_history_records (
    id bigint NOT NULL,
    source_table text NOT NULL,
    source_id bigint NOT NULL,
    operation text NOT NULL,
    reason text NOT NULL,
    user_id integer,
    thread_id integer,
    issue_id integer,
    issue_number character varying(50),
    event_type character varying(50),
    rating double precision,
    occurred_at timestamp with time zone,
    row_data jsonb NOT NULL,
    recorded_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT ck_reader_history_records_operation CHECK ((operation = ANY (ARRAY['update'::text, 'delete'::text])))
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
-- Name: roll_tag_filters; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.roll_tag_filters (
    user_id integer NOT NULL,
    include_mode character varying(3) DEFAULT 'any'::character varying NOT NULL,
    include_tag_ids integer[] DEFAULT '{}'::integer[] NOT NULL,
    exclude_tag_ids integer[] DEFAULT '{}'::integer[] NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT roll_tag_filters_exclude_bound CHECK ((cardinality(exclude_tag_ids) <= 100)),
    CONSTRAINT roll_tag_filters_include_bound CHECK ((cardinality(include_tag_ids) <= 100)),
    CONSTRAINT roll_tag_filters_mode_check CHECK (((include_mode)::text = ANY (ARRAY['any'::text, 'all'::text])))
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
    queue_exclusion_group_id integer,
    global_series_mapping_id integer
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
-- Name: events tr_events_reader_history_delete; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_events_reader_history_delete AFTER DELETE ON public.events FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: events tr_events_reader_history_update; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_events_reader_history_update AFTER UPDATE OF issue_id, thread_id, rating, type, issue_number, user_id, "timestamp", source_roll_event_id ON public.events FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: events trg_assign_event_owner; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER trg_assign_event_owner BEFORE INSERT OR UPDATE OF user_id, session_id, thread_id, issue_id, selected_thread_id, source_roll_event_id ON public.events FOR EACH ROW EXECUTE FUNCTION public.assign_event_owner();

--
-- Name: global_cbl_personal_state_snapshots tr_global_cbl_personal_state_snapshots_immutable; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_global_cbl_personal_state_snapshots_immutable BEFORE DELETE OR UPDATE ON public.global_cbl_personal_state_snapshots FOR EACH ROW EXECUTE FUNCTION public.prevent_global_cbl_personal_state_snapshot_mutation();

--
-- Name: global_comicvine_issue_mappings trg_global_comicvine_issue_identity_key; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER trg_global_comicvine_issue_identity_key BEFORE INSERT OR UPDATE ON public.global_comicvine_issue_mappings FOR EACH ROW EXECUTE FUNCTION public.enforce_global_comicvine_identity_key();

--
-- Name: global_comicvine_series_mappings trg_global_comicvine_series_identity_key; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER trg_global_comicvine_series_identity_key BEFORE INSERT OR UPDATE ON public.global_comicvine_series_mappings FOR EACH ROW EXECUTE FUNCTION public.enforce_global_comicvine_identity_key();

--
-- Name: issue_external_identity_mappings tr_issue_identity_mappings_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_issue_identity_mappings_reader_history AFTER DELETE OR UPDATE OF issue_id ON public.issue_external_identity_mappings FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: issue_metadata_corrections tr_issue_metadata_corrections_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_issue_metadata_corrections_reader_history AFTER DELETE ON public.issue_metadata_corrections FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: issue_read_operation_items tr_issue_read_operation_items_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_issue_read_operation_items_reader_history AFTER DELETE ON public.issue_read_operation_items FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: issues tr_issues_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_issues_reader_history BEFORE DELETE ON public.issues FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: reader_history_records tr_reader_history_records_immutable; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_reader_history_records_immutable BEFORE DELETE OR UPDATE ON public.reader_history_records FOR EACH ROW EXECUTE FUNCTION public.reader_history_records_immutable();

--
-- Name: thread_external_series_mappings tr_thread_series_mappings_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_thread_series_mappings_reader_history AFTER DELETE OR UPDATE OF thread_id ON public.thread_external_series_mappings FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: threads tr_threads_reader_history; Type: TRIGGER; Schema: public; Owner: -
--

CREATE TRIGGER tr_threads_reader_history BEFORE DELETE ON public.threads FOR EACH ROW EXECUTE FUNCTION public.archive_reader_history();

--
-- Name: global_cbl_definition_reconciliation_v; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.global_cbl_definition_reconciliation_v AS
 SELECT l.id AS custom_cbl_list_id,
    l.user_id,
    l.name AS legacy_name,
    a.definition_id,
    d.definition_key,
    d.name AS definition_name,
    d.mode AS definition_mode,
    d.source_cbl_source_list_id,
    d.source_revision_sha,
    d.source_content_hash,
    (d.authority_custom_cbl_list_id = l.id) AS is_authority_list,
    (EXISTS ( SELECT 1
           FROM public.global_cbl_definition_conflicts c
          WHERE (c.losing_custom_cbl_list_id = l.id))) AS has_conflict,
    ( SELECT count(*) AS count
           FROM public.global_cbl_definition_unresolved_references ur
          WHERE (ur.definition_id = a.definition_id)) AS unresolved_reference_count,
    s.id AS migration_snapshot_id
   FROM (((public.custom_cbl_lists l
     LEFT JOIN public.global_cbl_definition_adoptions a ON ((a.custom_cbl_list_id = l.id)))
     LEFT JOIN public.global_cbl_definitions d ON ((d.id = a.definition_id)))
     LEFT JOIN public.global_cbl_migration_snapshots s ON ((s.custom_cbl_list_id = l.id)));

--
-- Name: global_comicvine_mapping_reconciliation_report_v; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.global_comicvine_mapping_reconciliation_report_v AS
 SELECT mapping_kind,
    edition_key,
    global_mapping_id,
    winning_external_id,
    user_1_confirmed_external_ids,
    retained_user_1_confirmed,
    personal_mapping_count,
    distinct_user_count,
    confirmed_count,
    conflict_count
   FROM public.global_comicvine_mapping_reconciliation_v;

--
-- Name: global_comicvine_mapping_reconciliation_v; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.global_comicvine_mapping_reconciliation_v AS
 WITH claims(kind, identity_id, user_id, status) AS (
         SELECT 'series'::text AS "?column?",
            m_1.external_identity_id,
            t_1.user_id,
            m_1.status
           FROM (public.thread_external_series_mappings m_1
             JOIN public.threads t_1 ON ((t_1.id = m_1.thread_id)))
        UNION ALL
         SELECT 'issue'::text,
            m_1.external_identity_id,
            t_1.user_id,
            m_1.status
           FROM ((public.issue_external_identity_mappings m_1
             JOIN public.issues i ON ((i.id = m_1.issue_id)))
             JOIN public.threads t_1 ON ((t_1.id = i.thread_id)))
        ), totals AS (
         SELECT claims.kind,
            claims.identity_id,
            (count(*))::integer AS personal_count,
            (count(DISTINCT claims.user_id))::integer AS user_count,
            (count(*) FILTER (WHERE ((claims.status)::text = 'confirmed'::text)))::integer AS confirmed,
            bool_or(((claims.user_id = 1) AND ((claims.status)::text = 'confirmed'::text))) AS owner_confirmed
           FROM claims
          GROUP BY claims.kind, claims.identity_id
        ), mappings(kind, id, edition_key, identity_id) AS (
         SELECT 'series'::text AS "?column?",
            global_comicvine_series_mappings.id,
            global_comicvine_series_mappings.edition_key,
            global_comicvine_series_mappings.external_identity_id
           FROM public.global_comicvine_series_mappings
        UNION ALL
         SELECT 'issue'::text,
            global_comicvine_issue_mappings.id,
            global_comicvine_issue_mappings.edition_key,
            global_comicvine_issue_mappings.external_identity_id
           FROM public.global_comicvine_issue_mappings
        ), conflicts AS (
         SELECT global_comicvine_mapping_conflicts.mapping_kind,
            COALESCE(global_comicvine_mapping_conflicts.winning_issue_mapping_id, global_comicvine_mapping_conflicts.winning_series_mapping_id) AS id,
            (count(*))::integer AS unresolved
           FROM public.global_comicvine_mapping_conflicts
          WHERE (global_comicvine_mapping_conflicts.resolved_at IS NULL)
          GROUP BY global_comicvine_mapping_conflicts.mapping_kind, COALESCE(global_comicvine_mapping_conflicts.winning_issue_mapping_id, global_comicvine_mapping_conflicts.winning_series_mapping_id)
        )
 SELECT m.kind AS mapping_kind,
    m.edition_key,
    m.id AS global_mapping_id,
    e.external_id AS winning_external_id,
        CASE
            WHEN t.owner_confirmed THEN ARRAY[e.external_id]
            ELSE '{}'::character varying[]
        END AS user_1_confirmed_external_ids,
    COALESCE(t.owner_confirmed, false) AS retained_user_1_confirmed,
    COALESCE(t.personal_count, 0) AS personal_mapping_count,
    COALESCE(t.user_count, 0) AS distinct_user_count,
    COALESCE(t.confirmed, 0) AS confirmed_count,
    COALESCE(c.unresolved, 0) AS conflict_count
   FROM (((mappings m
     JOIN public.external_identities e ON ((e.id = m.identity_id)))
     LEFT JOIN totals t USING (kind, identity_id))
     LEFT JOIN conflicts c ON ((((c.mapping_kind)::text = m.kind) AND (c.id = m.id))));

--
-- Name: global_comicvine_mappings_reconciliation_v; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.global_comicvine_mappings_reconciliation_v AS
 SELECT mapping_kind,
    edition_key,
    global_mapping_id,
    winning_external_id,
    user_1_confirmed_external_ids,
    retained_user_1_confirmed,
    personal_mapping_count,
    distinct_user_count,
    confirmed_count,
    conflict_count
   FROM public.global_comicvine_mapping_reconciliation_v;

--
-- Name: global_comicvine_reconciliation_v; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.global_comicvine_reconciliation_v AS
 SELECT mapping_kind,
    edition_key,
    global_mapping_id,
    winning_external_id,
    user_1_confirmed_external_ids,
    retained_user_1_confirmed,
    personal_mapping_count,
    distinct_user_count,
    confirmed_count,
    conflict_count
   FROM public.global_comicvine_mapping_reconciliation_v;

--
-- Name: reader_history_events; Type: VIEW; Schema: public; Owner: -
--

CREATE VIEW public.reader_history_events AS
 SELECT id AS history_id,
    source_id AS event_id,
    operation,
    reason,
    user_id,
    thread_id,
    issue_id,
    issue_number,
    event_type,
    rating,
    occurred_at,
    row_data,
    recorded_at
   FROM public.reader_history_records
  WHERE (source_table = 'events'::text);
