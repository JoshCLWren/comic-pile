-- #7592 (part of #7590): re-own JSON legacy markers whose tracked issues were
-- closed before the columns were dropped. The schema-defaults guard fails when
-- a legacy: comment names a closed issue, so point these still-present JSON
-- columns at the open epic until the actual drop lands.

COMMENT ON COLUMN public.delivery_records.metadata_json IS 'legacy: #7590';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.details IS 'legacy: #7590';
COMMENT ON COLUMN public.issue_duplicate_reconciliations.undo_snapshot IS 'legacy: #7590';
COMMENT ON COLUMN public.reading_abandonment_operations.preview IS 'legacy: #7590';
COMMENT ON COLUMN public.recommendation_contexts.candidate_factors IS 'legacy: #7590';
COMMENT ON COLUMN public.release_sync_runs.failures IS 'legacy: #7590';
COMMENT ON COLUMN public.release_sync_runs.user_failures IS 'legacy: #7590';
COMMENT ON COLUMN public.snapshots.session_state IS 'legacy: #7590';
COMMENT ON COLUMN public.snapshots.thread_states IS 'legacy: #7590';
