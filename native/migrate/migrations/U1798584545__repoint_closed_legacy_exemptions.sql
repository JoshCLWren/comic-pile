-- #7597 and #7658 were closed with residual schema debt still marked against
-- them, which makes the schema defaults guard fail on fresh migrated schemas.
-- Re-point the still-live exemptions to the open owning epic (#7590) without
-- changing the underlying data shape.
COMMENT ON COLUMN public.queue_exclusion_groups.source_id IS 'legacy: #7590';
COMMENT ON COLUMN public.reader_history_issue_mappings.evidence_json IS 'legacy: #7590';
