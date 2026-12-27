-- #7111: give older source-backed shared definitions the catalog key.
--
-- Before #7111, a source-backed definition key held the first adopter's mode
-- and selection. Since #7111 the key is the catalog source and its authored
-- entry sequence (global_cbl/source_adoption.rs). An older definition whose
-- entries equal its catalog never matches the new key, so the next reader who
-- adopts that catalog gets a second, duplicate definition.
--
-- This migration changes only definitions whose entries hold exactly the
-- catalog's issue identities, in catalog order, with no unresolved reference
-- and without the first adopter's own waits or checkpoints. Each gets the
-- catalog key, the strict template default and the catalog positions, and
-- loses the first adopter's own issue ids. That is the shape a new definition
-- has. A definition that differs from its catalog, or carries its own waits or
-- checkpoints, is a personal adaptation and stays as it is. Rows keep their
-- ids, so adoptions, snapshots and evidence stay linked. A second run changes
-- nothing.

DO $$
BEGIN
    -- Exclude inserts and SELECT FOR UPDATE before deciding which keys are
    -- available. Ordinary readers can still read the definitions.
    LOCK TABLE public.global_cbl_definitions IN EXCLUSIVE MODE;

    CREATE TEMP TABLE tmp_rekey_7111 ON COMMIT DROP AS
    WITH catalog AS (
        SELECT
            d.id AS definition_id,
            d.definition_key,
            d.source_cbl_source_list_id AS source_list_id,
            'source_list:' || d.source_cbl_source_list_id::text || ':' || md5(
                COALESCE(
                    (
                        SELECT jsonb_agg(
                                   jsonb_build_object('position', c."position", 'comic', c.comic)
                                   ORDER BY c."position", c.id
                               )
                        FROM (
                            SELECT
                                se."position",
                                se.id,
                                CASE
                                    WHEN se.external_issue_identity_id IS NOT NULL THEN
                                        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id
                                    ELSE
                                        'catalog:' || se.series_name || '|' || se.issue_number || '|' ||
                                        COALESCE(se.volume_year::text, '') || '|' ||
                                        COALESCE(se.publication_year::text, '') || '|' ||
                                        COALESCE(esi.external_id, '')
                                END AS comic
                            FROM public.cbl_source_entries se
                            LEFT JOIN public.external_identities ei ON ei.id = se.external_issue_identity_id
                            LEFT JOIN public.external_identities esi ON esi.id = se.external_series_identity_id
                            WHERE se.list_id = d.source_cbl_source_list_id
                        ) c
                    ),
                    '[]'::jsonb
                )::text
            ) AS catalog_key
        FROM public.global_cbl_definitions d
        WHERE d.definition_key LIKE 'source_list:%'
          AND d.source_cbl_source_list_id IS NOT NULL
    ), candidates AS (
        SELECT DISTINCT ON (c.catalog_key) c.definition_id, c.source_list_id, c.catalog_key
        FROM catalog c
        WHERE c.definition_key <> c.catalog_key
          AND NOT EXISTS (
              SELECT 1 FROM public.global_cbl_definitions other
              WHERE other.definition_key = c.catalog_key
          )
          AND EXISTS (SELECT 1 FROM public.cbl_source_entries se WHERE se.list_id = c.source_list_id)
          AND NOT EXISTS (
              SELECT 1 FROM public.cbl_source_entries se
              WHERE se.list_id = c.source_list_id AND se.external_issue_identity_id IS NULL
          )
          AND NOT EXISTS (
              SELECT 1 FROM public.global_cbl_definition_entries e
              WHERE e.definition_id = c.definition_id AND e.external_issue_identity_id IS NULL
          )
          AND NOT EXISTS (
              SELECT 1 FROM public.global_cbl_definition_unresolved_references u
              WHERE u.definition_id = c.definition_id
          )
          AND NOT EXISTS (
              SELECT 1 FROM public.global_cbl_definition_entries e
              WHERE e.definition_id = c.definition_id
                AND (
                    e.gate <> 'none'
                    OR e.is_checkpoint
                    OR e.checkpoint_target_issue_ids::jsonb <> '[]'::jsonb
                )
          )
          AND (
              SELECT array_agg(e.external_issue_identity_id ORDER BY e."position", e.id)
              FROM public.global_cbl_definition_entries e
              WHERE e.definition_id = c.definition_id
          ) = (
              SELECT array_agg(se.external_issue_identity_id ORDER BY se."position", se.id)
              FROM public.cbl_source_entries se
              WHERE se.list_id = c.source_list_id
          )
        ORDER BY c.catalog_key, c.definition_id
    )
    -- The key, identity comparison and rank pairing share this snapshot.
    SELECT r.definition_id, r.catalog_key, e.id AS entry_id,
           se."position" AS catalog_position
    FROM candidates r
    JOIN LATERAL (
        SELECT e.id, row_number() OVER (ORDER BY e."position", e.id) AS rank
        FROM public.global_cbl_definition_entries e
        WHERE e.definition_id = r.definition_id
    ) e ON TRUE
    JOIN LATERAL (
        SELECT se."position", row_number() OVER (ORDER BY se."position", se.id) AS rank
        FROM public.cbl_source_entries se
        WHERE se.list_id = r.source_list_id
    ) se ON se.rank = e.rank;

    -- Two steps, because (definition_id, position) is unique at every row.
    UPDATE public.global_cbl_definition_entries e
    SET "position" = -1 - p.catalog_position
    FROM tmp_rekey_7111 p
    WHERE e.id = p.entry_id;

    UPDATE public.global_cbl_definition_entries e
    SET "position" = p.catalog_position, issue_id = NULL
    FROM tmp_rekey_7111 p
    WHERE e.id = p.entry_id;

    UPDATE public.global_cbl_definitions d
    SET definition_key = r.catalog_key, mode = 'strict', updated_at = NOW()
    FROM (SELECT DISTINCT definition_id, catalog_key FROM tmp_rekey_7111) r
    WHERE d.id = r.definition_id;
END $$;
