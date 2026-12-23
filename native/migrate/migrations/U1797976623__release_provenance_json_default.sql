-- releases.provenance_json stays until the drop PR (#7659), but the Rust
-- release writer no longer supplies it. The column is NOT NULL, so give it a
-- placeholder default for writers that omit it. The drop PR removes the column
-- and this default with it.
ALTER TABLE public.releases
    ALTER COLUMN provenance_json SET DEFAULT '{}'::json;
