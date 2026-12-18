-- Add unordered personal reading-list mode and a per-user preferred default
-- for future adopted/manual lists (#7229). This is a lossless widening: every
-- existing strict/loose list keeps its saved mode and metadata, and no list or
-- historical state is bulk-converted. The only default changed is user 1's
-- explicit strict preference row below ("safe bulk conversion" means future
-- lists for user 1, not rewriting existing lists).
--
-- The preferred default is nullable on purpose (#7229 scope: "No unrequested
-- account defaults changed for other readers"). An unset preference keeps
-- today's behavior: manual lists default to strict and adoption seeds the
-- definition's authored mode (#7227 owner decision: templates may suggest an
-- adoption default but never override a personal choice). User 1 explicitly
-- directs strict, so user 1 gets an explicit row.

ALTER TABLE public.custom_cbl_lists
    DROP CONSTRAINT IF EXISTS ck_custom_cbl_lists_mode;
ALTER TABLE public.custom_cbl_lists
    ALTER COLUMN mode TYPE character varying(9);
ALTER TABLE public.custom_cbl_lists
    ADD CONSTRAINT ck_custom_cbl_lists_mode
    CHECK ((mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));

-- global_cbl_definition_reconciliation_v reads definitions.mode, so the type
-- widening runs while the view is dropped; it is recreated verbatim below.
DROP VIEW IF EXISTS public.global_cbl_definition_reconciliation_v;
ALTER TABLE public.global_cbl_definitions
    DROP CONSTRAINT IF EXISTS ck_global_cbl_definitions_mode;
ALTER TABLE public.global_cbl_definitions
    ALTER COLUMN mode TYPE character varying(9);
ALTER TABLE public.global_cbl_definitions
    ADD CONSTRAINT ck_global_cbl_definitions_mode
    CHECK ((mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));
CREATE OR REPLACE VIEW public.global_cbl_definition_reconciliation_v AS
SELECT
    l.id AS custom_cbl_list_id,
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
    EXISTS (
        SELECT 1
        FROM public.global_cbl_definition_conflicts c
        WHERE c.losing_custom_cbl_list_id = l.id
    ) AS has_conflict,
    (
        SELECT COUNT(*)
        FROM public.global_cbl_definition_unresolved_references ur
        WHERE ur.definition_id = a.definition_id
    ) AS unresolved_reference_count,
    s.id AS migration_snapshot_id
FROM public.custom_cbl_lists l
LEFT JOIN public.global_cbl_definition_adoptions a
    ON a.custom_cbl_list_id = l.id
LEFT JOIN public.global_cbl_definitions d
    ON d.id = a.definition_id
LEFT JOIN public.global_cbl_migration_snapshots s
    ON s.custom_cbl_list_id = l.id;

ALTER TABLE public.user_preferences
    ADD COLUMN IF NOT EXISTS default_reading_list_mode character varying(9);
ALTER TABLE public.user_preferences
    DROP CONSTRAINT IF EXISTS ck_user_preferences_default_reading_list_mode;
ALTER TABLE public.user_preferences
    ADD CONSTRAINT ck_user_preferences_default_reading_list_mode
    CHECK ((default_reading_list_mode)::text = ANY (ARRAY['strict'::text, 'loose'::text, 'unordered'::text]));

-- Owner-directed (#7229): user 1 explicitly wants strict for future lists.
-- Guarded by user existence so fresh databases without a user 1 stay valid;
-- the FK on user_id would otherwise refuse the row. Every other reader keeps
-- NULL (unset) and therefore no changed effective default.
INSERT INTO public.user_preferences (user_id, theme, default_reading_list_mode, created_at, updated_at)
SELECT 1, 'classic', 'strict', NOW(), NOW()
WHERE EXISTS (SELECT 1 FROM public.users WHERE id = 1)
ON CONFLICT (user_id) DO UPDATE
SET default_reading_list_mode = 'strict',
    updated_at = NOW();
