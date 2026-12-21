-- Keyset access paths for #7605 (CBL catalog, sources, candidates and global
-- Reading List discovery). Each index matches one ORDER BY after its filter
-- columns so a page is an index range seek, not a sort over a full scan.

-- v2 /cblSources and v1 browse, name order: (name, source_path, id).
CREATE INDEX IF NOT EXISTS ix_cbl_source_list_active_name_path_id
    ON public.cbl_source_lists USING btree (active, name, source_path, id);

-- v2 /cblSources, path order: (source_path, name, id).
CREATE INDEX IF NOT EXISTS ix_cbl_source_list_active_path_name_id
    ON public.cbl_source_lists USING btree (active, source_path, name, id);

-- /cblOccurrences filters entries by exact external issue identity, then
-- orders by catalog list and position.
CREATE INDEX IF NOT EXISTS ix_cbl_source_entry_issue_list_position
    ON public.cbl_source_entries USING btree
    (external_issue_identity_id, list_id, position, id);

-- /globalCblDefinitions orders by lower(name), id after search/ownership.
CREATE INDEX IF NOT EXISTS ix_global_cbl_definition_name_order
    ON public.global_cbl_definitions USING btree (lower(name), id);
