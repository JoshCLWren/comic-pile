-- No-op: the original draft referenced global_comicvine_issue_mappings.issue_id,
-- which does not exist in the schema (global mappings are keyed by
-- external_identity_id / identity_key, not local issue rows). Identity
-- reconciliation belongs in a migration that follows the actual schema.
SELECT 1;
