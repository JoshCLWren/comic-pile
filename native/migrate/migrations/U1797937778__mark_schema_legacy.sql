-- #7592 (part of #7590): mark every current schema-defaults violation with a
-- schema comment so the #7592 schema guard passes on main. Each marker names
-- the open issue that removes the violation; the guard fails when that issue
-- closes, so the exemption cannot outlive the fix.
--
-- R1 json/jsonb columns: legacy markers for today's debt. Payload columns
-- point at the open owner decision (#7590) or their normalization drop issue;
-- queryable violations point at their fix lane.
-- R2 *_id / *_ids columns without an FK: external-id for provider-owned ids,
-- legacy markers for local debt and snapshot ledgers (owner decision #7590).
-- R3 foreign keys without a leading index: legacy markers against #7599.

COMMENT ON COLUMN public.catalog_commit_receipts.response_json IS 'legacy: #7661';
COMMENT ON COLUMN public.cbl_adoption_receipts.response_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_entries.checkpoint_target_issue_ids IS 'legacy: #7596';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.after_state_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.before_state_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.response_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.undo_response_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_source_links.overlap_decisions_json IS 'legacy: #7661';
COMMENT ON COLUMN public.custom_cbl_source_links.selections_json IS 'legacy: #7661';
COMMENT ON COLUMN public.delivery_records.metadata_json IS 'legacy: #7662';
COMMENT ON COLUMN public.events.context IS 'legacy: #7602';
COMMENT ON COLUMN public.events.recommendation_context IS 'legacy: #7590';
COMMENT ON COLUMN public.events.rolling_recommendation_context IS 'legacy: #7590';
COMMENT ON COLUMN public.external_identities.metadata_json IS 'legacy: #7575';
COMMENT ON COLUMN public.global_cbl_definition_entries.checkpoint_target_issue_ids IS 'legacy: #7596';
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.global_cbl_migration_snapshots.snapshot_json IS 'legacy: #7661';
COMMENT ON COLUMN public.global_cbl_personal_state_snapshots.definition_identity_sequence IS 'legacy: #7661';
COMMENT ON COLUMN public.global_cbl_personal_state_snapshots.personal_state_json IS 'legacy: #7661';
COMMENT ON COLUMN public.global_comicvine_issue_mappings.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.global_comicvine_series_mappings.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.details IS 'legacy: #7662';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.undo_snapshot IS 'legacy: #7662';
COMMENT ON COLUMN public.issue_external_identity_mappings.evidence_json IS 'legacy: #7658';
COMMENT ON COLUMN public.reader_history_records.row_data IS 'legacy: #7657';
COMMENT ON COLUMN public.reading_abandonment_operations.preview IS 'legacy: #7662';
COMMENT ON COLUMN public.recommendation_contexts.candidate_factors IS 'legacy: #7660';
COMMENT ON COLUMN public.release_sync_runs.failures IS 'legacy: #7662';
COMMENT ON COLUMN public.release_sync_runs.user_failures IS 'legacy: #7662';
COMMENT ON COLUMN public.releases.provenance_json IS 'legacy: #7659';
COMMENT ON COLUMN public.snapshot_state_extras.value IS 'legacy: #7590';
COMMENT ON COLUMN public.snapshots.session_state IS 'legacy: #7656';
COMMENT ON COLUMN public.snapshots.thread_states IS 'legacy: #7656';
COMMENT ON COLUMN public.threads.manual_creator_credits IS 'legacy: #7586';

COMMENT ON COLUMN public.comicvine_entities.comicvine_id IS 'external-id';
COMMENT ON COLUMN public.comicvine_issues.comicvine_id IS 'external-id';
COMMENT ON COLUMN public.comicvine_issues.volume_comicvine_id IS 'external-id';
COMMENT ON COLUMN public.comicvine_volumes.comicvine_id IS 'external-id';
COMMENT ON COLUMN public.comicvine_volumes.publisher_comicvine_id IS 'external-id';
COMMENT ON COLUMN public.mapping_evidence.comicvine_issue_id IS 'external-id';
COMMENT ON COLUMN public.mapping_evidence.comicvine_volume_id IS 'external-id';
COMMENT ON COLUMN public.mapping_evidence.volume_id IS 'external-id';
COMMENT ON COLUMN public.series_publication_status.metron_series_id IS 'external-id';

COMMENT ON COLUMN public.cbl_adoption_receipts.cbl_source_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.collection_exclusions.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.collection_exclusions.origin_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.collection_exclusions.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.continuing_external_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.waiting_external_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.list_id IS 'legacy: #7590';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.source_list_id IS 'legacy: #7590';
COMMENT ON COLUMN public.custom_cbl_replacement_snapshots.user_id IS 'legacy: #7590';
COMMENT ON COLUMN public.events.issue_id IS 'legacy: #7599';
COMMENT ON COLUMN public.events.selected_thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.events.thread_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_conflicts.losing_custom_cbl_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_conflicts.winning_custom_cbl_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_entries.external_issue_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_entries.issue_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_source_links.cbl_source_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.custom_cbl_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.external_issue_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.external_series_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definitions.authority_custom_cbl_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definitions.authority_user_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_definitions.source_cbl_source_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_cbl_migration_snapshot_entries.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_migration_snapshot_entry_targets.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_migration_snapshot_fields.custom_cbl_list_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_migration_snapshot_fields.source_cbl_source_list_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_migration_snapshot_fields.user_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_migration_snapshots.user_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_sequence_entries.external_issue_identity_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_sequence_entries.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_sequence_targets.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_state_dependencies.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_states.exclusion_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_states.external_issue_identity_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_states.mapped_issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_states.queue_thread_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_snapshot_states.read_issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.global_cbl_personal_state_snapshots.custom_cbl_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_comicvine_issue_mappings.decided_by_user_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.competing_external_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.winning_issue_mapping_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.winning_series_mapping_id IS 'legacy: #7599';
COMMENT ON COLUMN public.global_comicvine_series_mappings.decided_by_user_id IS 'legacy: #7599';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.canonical_issue_id IS 'legacy: #7599';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.duplicate_issue_ids IS 'legacy: #7598';
COMMENT ON COLUMN public.issue_read_operation_items.thread_id IS 'legacy: #7599';
COMMENT ON COLUMN public.mapping_evidence.source_list_id IS 'legacy: #7590';
COMMENT ON COLUMN public.performance_metrics.user_id IS 'legacy: #7599';
COMMENT ON COLUMN public.queue_exclusion_groups.source_id IS 'legacy: #7597';
COMMENT ON COLUMN public.reader_history_records.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_records.source_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_records.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reader_history_records.user_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_abandonment_entries.entry_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_abandonment_operations.anchor_issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_abandonment_operations.list_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_abandonment_operations.queue_exclusion_group_id IS 'legacy: #7599';
COMMENT ON COLUMN public.reading_abandonment_targets.collection_exclusion_id IS 'legacy: #7599';
COMMENT ON COLUMN public.reading_abandonment_targets.issue_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_abandonment_targets.thread_id IS 'legacy: #7598';
COMMENT ON COLUMN public.reading_order_items.reading_order_id IS 'legacy: #7599';
COMMENT ON COLUMN public.reading_order_items.thread_id IS 'legacy: #7599';
COMMENT ON COLUMN public.reading_orders.user_id IS 'legacy: #7599';
COMMENT ON COLUMN public.roll_tag_filters.exclude_tag_ids IS 'legacy: #7597';
COMMENT ON COLUMN public.roll_tag_filters.include_tag_ids IS 'legacy: #7597';
COMMENT ON COLUMN public.series_publication_status.external_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.snapshot_issue_states.catalog_issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.snapshot_issue_states.issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.snapshot_thread_states.next_unread_issue_id IS 'legacy: #7590';
COMMENT ON COLUMN public.tag_assignments.target_id IS 'legacy: #7597';
COMMENT ON COLUMN public.thread_release_follows.append_list_id IS 'legacy: #7599';
COMMENT ON COLUMN public.thread_release_follows.external_identity_id IS 'legacy: #7599';
COMMENT ON COLUMN public.threads.next_unread_issue_id IS 'legacy: #7599';
