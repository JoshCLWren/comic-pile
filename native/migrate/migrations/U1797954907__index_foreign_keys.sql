-- #7599 (part of #7590): give every foreign key a leading-column index (ADR R3).
--
-- One index per foreign key that the #7592 schema guard reported without an
-- index whose leading columns match the FK columns, in order. The inventory
-- comes from the guard on the migrated catalog, not from the issue's list:
-- tables dropped since the audit (for example reading_plan_release_sources)
-- have no FK left to index.
--
-- This migration also clears the `legacy: #7599` exemptions that
-- U1797937778__mark_schema_legacy.sql put on these columns. Once #7599 closes,
-- a leftover marker would fail the guard's closed-issue check, so every
-- exemption this issue owns must go with the fix.

CREATE INDEX ix_cbl_adoption_receipts_cbl_source_list_id
    ON public.cbl_adoption_receipts (cbl_source_list_id);
CREATE INDEX ix_custom_cbl_overlap_decisions_continuing
    ON public.custom_cbl_overlap_decisions (continuing_external_identity_id);
CREATE INDEX ix_custom_cbl_overlap_decisions_waiting
    ON public.custom_cbl_overlap_decisions (waiting_external_identity_id);
CREATE INDEX ix_custom_cbl_overlap_decisions_list_user
    ON public.custom_cbl_overlap_decisions (list_id, user_id);
CREATE INDEX ix_events_thread_id ON public.events (thread_id);
CREATE INDEX ix_events_issue_id ON public.events (issue_id);
CREATE INDEX ix_global_cbl_definition_conflicts_losing_list
    ON public.global_cbl_definition_conflicts (losing_custom_cbl_list_id);
CREATE INDEX ix_global_cbl_definition_conflicts_winning_list
    ON public.global_cbl_definition_conflicts (winning_custom_cbl_list_id);
CREATE INDEX ix_global_cbl_definition_entries_external_issue
    ON public.global_cbl_definition_entries (external_issue_identity_id);
CREATE INDEX ix_global_cbl_definition_entries_issue
    ON public.global_cbl_definition_entries (issue_id);
CREATE INDEX ix_global_cbl_definition_source_links_source_list
    ON public.global_cbl_definition_source_links (cbl_source_list_id);
CREATE INDEX ix_global_cbl_unresolved_refs_external_issue
    ON public.global_cbl_definition_unresolved_references (external_issue_identity_id);
CREATE INDEX ix_global_cbl_unresolved_refs_custom_list
    ON public.global_cbl_definition_unresolved_references (custom_cbl_list_id);
CREATE INDEX ix_global_cbl_unresolved_refs_external_series
    ON public.global_cbl_definition_unresolved_references (external_series_identity_id);
CREATE INDEX ix_global_cbl_definitions_authority_list
    ON public.global_cbl_definitions (authority_custom_cbl_list_id);
CREATE INDEX ix_global_cbl_definitions_authority_user
    ON public.global_cbl_definitions (authority_user_id);
CREATE INDEX ix_global_cbl_definitions_source_list
    ON public.global_cbl_definitions (source_cbl_source_list_id);
CREATE INDEX ix_global_cbl_personal_state_snapshots_list
    ON public.global_cbl_personal_state_snapshots (custom_cbl_list_id);
CREATE INDEX ix_global_comicvine_issue_mappings_decided_by
    ON public.global_comicvine_issue_mappings (decided_by_user_id);
CREATE INDEX ix_global_comicvine_conflicts_competing
    ON public.global_comicvine_mapping_conflicts (competing_external_identity_id);
CREATE INDEX ix_global_comicvine_conflicts_winning_issue
    ON public.global_comicvine_mapping_conflicts (winning_issue_mapping_id);
CREATE INDEX ix_global_comicvine_conflicts_winning_series
    ON public.global_comicvine_mapping_conflicts (winning_series_mapping_id);
CREATE INDEX ix_global_comicvine_series_mappings_decided_by
    ON public.global_comicvine_series_mappings (decided_by_user_id);
CREATE INDEX ix_issue_duplicate_reconciliations_canonical
    ON public.issue_duplicate_reconciliations (canonical_issue_id);
CREATE INDEX ix_issue_read_operation_items_thread_id
    ON public.issue_read_operation_items (thread_id);
CREATE INDEX ix_performance_metrics_user_id ON public.performance_metrics (user_id);
CREATE INDEX ix_reading_abandonment_operations_group
    ON public.reading_abandonment_operations (queue_exclusion_group_id);
CREATE INDEX ix_reading_abandonment_targets_exclusion
    ON public.reading_abandonment_targets (collection_exclusion_id);
CREATE INDEX ix_reading_order_items_reading_order_id
    ON public.reading_order_items (reading_order_id);
CREATE INDEX ix_reading_order_items_thread_id
    ON public.reading_order_items (thread_id);
CREATE INDEX ix_reading_orders_user_id ON public.reading_orders (user_id);
CREATE INDEX ix_series_publication_status_external_identity
    ON public.series_publication_status (external_identity_id);
CREATE INDEX ix_thread_release_follows_append_list_id
    ON public.thread_release_follows (append_list_id);
CREATE INDEX ix_thread_release_follows_external_identity
    ON public.thread_release_follows (external_identity_id);
-- The frontier FKs are MATCH SIMPLE, so rows with a NULL frontier are never
-- checked; a partial index covers exactly the rows the RI checks can see and
-- keeps the (unique-id, frontier) index from duplicating the primary key.
CREATE INDEX ix_threads_next_unread_issue_id
    ON public.threads (next_unread_issue_id)
    WHERE next_unread_issue_id IS NOT NULL;
CREATE INDEX ix_threads_frontier
    ON public.threads (id, next_unread_issue_id)
    WHERE next_unread_issue_id IS NOT NULL;

COMMENT ON COLUMN public.cbl_adoption_receipts.cbl_source_list_id IS NULL;
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.continuing_external_identity_id IS NULL;
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.list_id IS NULL;
COMMENT ON COLUMN public.custom_cbl_overlap_decisions.waiting_external_identity_id IS NULL;
COMMENT ON COLUMN public.events.issue_id IS NULL;
COMMENT ON COLUMN public.events.thread_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_conflicts.losing_custom_cbl_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_conflicts.winning_custom_cbl_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_entries.external_issue_identity_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_entries.issue_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_source_links.cbl_source_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.custom_cbl_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.external_issue_identity_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definition_unresolved_references.external_series_identity_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definitions.authority_custom_cbl_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definitions.authority_user_id IS NULL;
COMMENT ON COLUMN public.global_cbl_definitions.source_cbl_source_list_id IS NULL;
COMMENT ON COLUMN public.global_cbl_personal_state_snapshots.custom_cbl_list_id IS NULL;
COMMENT ON COLUMN public.global_comicvine_issue_mappings.decided_by_user_id IS NULL;
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.competing_external_identity_id IS NULL;
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.winning_issue_mapping_id IS NULL;
COMMENT ON COLUMN public.global_comicvine_mapping_conflicts.winning_series_mapping_id IS NULL;
COMMENT ON COLUMN public.global_comicvine_series_mappings.decided_by_user_id IS NULL;
COMMENT ON COLUMN public.issue_duplicate_reconciliations.canonical_issue_id IS NULL;
COMMENT ON COLUMN public.issue_read_operation_items.thread_id IS NULL;
COMMENT ON COLUMN public.performance_metrics.user_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_operations.queue_exclusion_group_id IS NULL;
COMMENT ON COLUMN public.reading_abandonment_targets.collection_exclusion_id IS NULL;
COMMENT ON COLUMN public.reading_order_items.reading_order_id IS NULL;
COMMENT ON COLUMN public.reading_order_items.thread_id IS NULL;
COMMENT ON COLUMN public.reading_orders.user_id IS NULL;
COMMENT ON COLUMN public.series_publication_status.external_identity_id IS NULL;
COMMENT ON COLUMN public.thread_release_follows.append_list_id IS NULL;
COMMENT ON COLUMN public.thread_release_follows.external_identity_id IS NULL;
COMMENT ON COLUMN public.threads.next_unread_issue_id IS NULL;
