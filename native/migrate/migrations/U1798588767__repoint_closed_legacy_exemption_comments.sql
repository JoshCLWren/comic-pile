-- Repair stale schema-default exemptions that still name closed issues.
-- The underlying debt remains owned by the open epic #7590.
COMMENT ON COLUMN public.queue_exclusion_groups.source_id IS 'legacy: #7590';
COMMENT ON COLUMN public.reader_history_issue_mappings.evidence_json IS 'legacy: #7590';
