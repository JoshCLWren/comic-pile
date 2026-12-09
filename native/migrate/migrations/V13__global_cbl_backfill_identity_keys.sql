-- #6289: repair the V12 shared-definition backfill so equivalent Reading Lists
-- collapse on canonical comic identity and authored rules instead of
-- reader-local issue ids.
--
-- V12 is already applied on deployed databases and refinery refuses an edited
-- applied migration, so the correction ships append-only. This reconciles the
-- definitions V12 created under its old key scheme and re-runs the corrected
-- backfill. Legacy custom_cbl_* rows stay authoritative and are never deleted;
-- only derived shared-catalog rows are rebuilt. Re-running is idempotent and
-- keeps definition, adoption, conflict, and snapshot references stable once
-- reconciled.

DO $$
DECLARE
    rec RECORD;
    v_definition_id integer;
    v_authority_list_id integer;
    v_source_list_id integer;
    v_source_revision_sha character varying(64);
    v_source_content_hash character varying(64);
    v_definition_key text;
    v_name character varying(200);
    v_description text;
    v_mode character varying(6);
    v_authority_user_id integer;
BEGIN
    -- Build per-list keys from canonical comic identities and authored rules.
    -- Local issue ids differ between readers, so they must not make equivalent
    -- adopted definitions look distinct. Conversely, source provenance alone
    -- is not enough: readers may intentionally customize the same source list.
    CREATE TEMP TABLE tmp_cbl_list_keys_v13 ON COMMIT DROP AS
    WITH entry_fingerprints AS (
        SELECT
            e.list_id,
            jsonb_agg(
                jsonb_build_object(
                    'position', e."position",
                    'comic', COALESCE(
                        'identity:' || ei.provider || ':' || ei.entity_type || ':' || ei.external_id,
                        'issue:' || i.issue_number
                    ),
                    'is_checkpoint', e.is_checkpoint,
                    'checkpoint_target_issue_identities', COALESCE((
                        SELECT jsonb_agg(
                            COALESCE(
                                'identity:' || target_identity.provider || ':' || target_identity.entity_type || ':' || target_identity.external_id,
                                'issue:' || target_issue.issue_number
                            ) ORDER BY target.ordinality
                        )
                        FROM jsonb_array_elements_text(e.checkpoint_target_issue_ids::jsonb)
                            WITH ORDINALITY AS target(issue_id, ordinality)
                        JOIN public.issues target_issue ON target_issue.id = target.issue_id::integer
                        LEFT JOIN LATERAL (
                            SELECT candidate.provider, candidate.entity_type, candidate.external_id
                            FROM public.issue_external_identity_mappings target_mapping
                            JOIN public.external_identities candidate
                              ON candidate.id = target_mapping.external_identity_id
                            WHERE target_mapping.issue_id = target_issue.id
                              AND target_mapping.status = 'confirmed'
                              AND candidate.provider = 'comicvine'
                              AND candidate.entity_type = 'issue'
                            ORDER BY target_mapping.id
                            LIMIT 1
                        ) target_identity ON TRUE
                    ), '[]'::jsonb),
                    'gate', e.gate
                ) ORDER BY e."position", e.id
            ) AS entries_json
        FROM public.custom_cbl_entries e
        JOIN public.issues i ON i.id = e.issue_id
        LEFT JOIN LATERAL (
            SELECT candidate.provider, candidate.entity_type, candidate.external_id
            FROM public.issue_external_identity_mappings m
            JOIN public.external_identities candidate ON candidate.id = m.external_identity_id
            WHERE m.issue_id = e.issue_id
              AND m.status = 'confirmed'
              AND candidate.provider = 'comicvine'
              AND candidate.entity_type = 'issue'
            ORDER BY m.id
            LIMIT 1
        ) ei ON TRUE
        GROUP BY e.list_id
    )
    SELECT
        l.id AS list_id,
        l.user_id,
        l.name,
        l.description,
        l.mode,
        sl.cbl_source_list_id,
        sl.source_revision_sha,
        sl.source_content_hash,
        CASE
            WHEN sl.cbl_source_list_id IS NOT NULL THEN
                'source_list:' || sl.cbl_source_list_id::text || ':' || md5(
                    jsonb_build_object(
                        'mode', l.mode,
                        'entries', COALESCE(ef.entries_json, '[]'::jsonb)
                    )::text
                )
            ELSE 'authored:' || md5(
                jsonb_build_object(
                    'name', l.name,
                    'description', l.description,
                    'mode', l.mode,
                    'entries', COALESCE(ef.entries_json, '[]'::jsonb)
                )::text
            )
        END AS definition_key
    FROM public.custom_cbl_lists l
    LEFT JOIN public.custom_cbl_source_links sl ON sl.custom_cbl_list_id = l.id
    LEFT JOIN entry_fingerprints ef ON ef.list_id = l.id;

    CREATE TEMP TABLE tmp_cbl_key_authority_v13 ON COMMIT DROP AS
    SELECT DISTINCT ON (definition_key)
        definition_key,
        list_id AS authority_list_id,
        user_id AS authority_user_id,
        name,
        description,
        mode,
        cbl_source_list_id,
        source_revision_sha,
        source_content_hash
    FROM tmp_cbl_list_keys_v13
    ORDER BY
        definition_key,
        CASE WHEN user_id = 1 THEN 0 ELSE 1 END,
        user_id,
        list_id;

    -- V12 keyed definitions by reader-local issue ids (and by the bare
    -- source-list id). Rebuild that key set so definitions created by the
    -- already-applied V12 backfill can be reconciled precisely: only keys the
    -- corrected derivation no longer produces are retired. Definitions whose
    -- legacy list has since been deleted appear in neither set and survive.
    CREATE TEMP TABLE tmp_v12_definition_keys_v13 ON COMMIT DROP AS
    WITH entry_fingerprints AS (
        SELECT
            e.list_id,
            jsonb_agg(
                jsonb_build_object(
                    'position', e."position",
                    'issue_id', e.issue_id,
                    'is_checkpoint', e.is_checkpoint,
                    'checkpoint_target_issue_ids', e.checkpoint_target_issue_ids::jsonb,
                    'gate', e.gate
                ) ORDER BY e."position", e.id
            ) AS entries_json
        FROM public.custom_cbl_entries e
        GROUP BY e.list_id
    )
    SELECT
        CASE
            WHEN sl.cbl_source_list_id IS NOT NULL THEN 'source_list:' || sl.cbl_source_list_id::text
            ELSE 'authored:' || md5(
                jsonb_build_object(
                    'name', l.name,
                    'description', l.description,
                    'mode', l.mode,
                    'entries', COALESCE(ef.entries_json, '[]'::jsonb)
                )::text
            )
        END AS definition_key
    FROM public.custom_cbl_lists l
    LEFT JOIN public.custom_cbl_source_links sl ON sl.custom_cbl_list_id = l.id
    LEFT JOIN entry_fingerprints ef ON ef.list_id = l.id;

    DELETE FROM public.global_cbl_definitions d
    WHERE d.definition_key IN (SELECT definition_key FROM tmp_v12_definition_keys_v13)
      AND d.definition_key NOT IN (SELECT definition_key FROM tmp_cbl_key_authority_v13);

    -- Insert definitions (idempotent by definition_key).
    FOR rec IN SELECT * FROM tmp_cbl_key_authority_v13 LOOP
        INSERT INTO public.global_cbl_definitions (
            definition_key, name, description, mode,
            authority_user_id, authority_custom_cbl_list_id,
            source_cbl_source_list_id, source_revision_sha, source_content_hash,
            created_at, updated_at
        ) VALUES (
            rec.definition_key, rec.name, rec.description, rec.mode,
            rec.authority_user_id, rec.authority_list_id,
            rec.cbl_source_list_id, rec.source_revision_sha, rec.source_content_hash,
            now(), now()
        )
        ON CONFLICT (definition_key) DO UPDATE SET
            name = EXCLUDED.name,
            description = EXCLUDED.description,
            mode = EXCLUDED.mode,
            authority_user_id = EXCLUDED.authority_user_id,
            authority_custom_cbl_list_id = EXCLUDED.authority_custom_cbl_list_id,
            source_cbl_source_list_id = EXCLUDED.source_cbl_source_list_id,
            source_revision_sha = EXCLUDED.source_revision_sha,
            source_content_hash = EXCLUDED.source_content_hash,
            updated_at = now();
    END LOOP;

    -- Insert entries from authority list for each definition (idempotent).
    FOR rec IN
        SELECT d.id AS definition_id, d.definition_key, d.authority_custom_cbl_list_id
        FROM public.global_cbl_definitions d
        WHERE d.definition_key IN (SELECT definition_key FROM tmp_cbl_key_authority_v13)
    LOOP
        INSERT INTO public.global_cbl_definition_entries (
            definition_id, "position", issue_id, external_issue_identity_id,
            is_checkpoint, checkpoint_target_issue_ids, gate, created_at
        )
        SELECT
            rec.definition_id,
            e."position",
            e.issue_id,
            (
                -- Reuse the existing issue -> external identity mapping so the
                -- shared definition keeps a canonical comic reference that
                -- survives deletion of the author's personal issue row.
                SELECT m.external_identity_id
                FROM public.issue_external_identity_mappings m
                JOIN public.external_identities ei ON ei.id = m.external_identity_id
                WHERE m.issue_id = e.issue_id
                  AND m.status = 'confirmed'
                  AND ei.provider = 'comicvine'
                  AND ei.entity_type = 'issue'
                ORDER BY m.id
                LIMIT 1
            ),
            e.is_checkpoint,
            e.checkpoint_target_issue_ids,
            e.gate,
            now()
        FROM public.custom_cbl_entries e
        WHERE e.list_id = rec.authority_custom_cbl_list_id
        ON CONFLICT (definition_id, "position") DO NOTHING;
    END LOOP;

    -- Insert definition-level source links (idempotent).
    INSERT INTO public.global_cbl_definition_source_links (
        definition_id, cbl_source_list_id, source_revision_sha, source_content_hash, created_at
    )
    SELECT
        d.id,
        d.source_cbl_source_list_id,
        COALESCE(d.source_revision_sha, ''),
        COALESCE(d.source_content_hash, ''),
        now()
    FROM public.global_cbl_definitions d
    WHERE d.source_cbl_source_list_id IS NOT NULL
      AND d.definition_key IN (SELECT definition_key FROM tmp_cbl_key_authority_v13)
        ON CONFLICT (definition_id, cbl_source_list_id) DO UPDATE SET
            source_revision_sha = EXCLUDED.source_revision_sha,
            source_content_hash = EXCLUDED.source_content_hash;

    -- Insert adoptions for every legacy list (idempotent).
    INSERT INTO public.global_cbl_definition_adoptions (
        definition_id, user_id, custom_cbl_list_id, adopted_at
    )
    SELECT
        d.id,
        k.user_id,
        k.list_id,
        now()
    FROM tmp_cbl_list_keys_v13 k
    JOIN public.global_cbl_definitions d ON d.definition_key = k.definition_key
    ON CONFLICT (custom_cbl_list_id) DO NOTHING;

    -- Record conflicts for non-authority lists that mapped to same key (idempotent).
    INSERT INTO public.global_cbl_definition_conflicts (
        definition_id, losing_custom_cbl_list_id, winning_custom_cbl_list_id, reason, created_at
    )
    SELECT
        d.id,
        k.list_id,
        a.authority_list_id,
        'equivalent_definition_key_preferred_user_1',
        now()
    FROM tmp_cbl_list_keys_v13 k
    JOIN tmp_cbl_key_authority_v13 a ON a.definition_key = k.definition_key
    JOIN public.global_cbl_definitions d ON d.definition_key = k.definition_key
    WHERE k.list_id <> a.authority_list_id
    ON CONFLICT (definition_id, losing_custom_cbl_list_id) DO NOTHING;

    -- Immutable migration snapshots for every legacy list (idempotent).
    INSERT INTO public.global_cbl_migration_snapshots (
        custom_cbl_list_id, user_id, definition_key, snapshot_json, created_at
    )
    SELECT
        k.list_id,
        k.user_id,
        k.definition_key,
        jsonb_build_object(
            'custom_cbl_list_id', k.list_id,
            'user_id', k.user_id,
            'name', k.name,
            'description', k.description,
            'mode', k.mode,
            'source_cbl_source_list_id', k.cbl_source_list_id,
            'source_revision_sha', k.source_revision_sha,
            'source_content_hash', k.source_content_hash,
            'entries', COALESCE((
                SELECT jsonb_agg(
                    jsonb_build_object(
                        'position', e."position",
                        'issue_id', e.issue_id,
                        'is_checkpoint', e.is_checkpoint,
                        'checkpoint_target_issue_ids', e.checkpoint_target_issue_ids::jsonb,
                        'gate', e.gate
                    ) ORDER BY e."position", e.id
                )
                FROM public.custom_cbl_entries e
                WHERE e.list_id = k.list_id
            ), '[]'::jsonb)
        ),
        now()
    FROM tmp_cbl_list_keys_v13 k
    ON CONFLICT (custom_cbl_list_id) DO NOTHING;

    -- Durable unresolved references: source entries that have no external issue
    -- identity and therefore cannot be canonically resolved. Kept as evidence.
    -- Dedupe per definition+source-entry position so equivalent legacy lists do
    -- not multiply unresolved evidence rows.
    INSERT INTO public.global_cbl_definition_unresolved_references (
        definition_id, custom_cbl_list_id, "position",
        external_issue_identity_id, external_series_identity_id,
        series_name, issue_number, volume_year, publication_year,
        evidence_json, created_at
    )
    SELECT
        d.id,
        a.authority_list_id,
        se."position",
        se.external_issue_identity_id,
        se.external_series_identity_id,
        se.series_name,
        se.issue_number,
        se.volume_year,
        se.publication_year,
        jsonb_build_object(
            'source', 'cbl_source_entry',
            'cbl_source_entry_id', se.id,
            'cbl_source_list_id', se.list_id,
            'reason', 'missing_external_issue_identity'
        ),
        now()
    FROM tmp_cbl_key_authority_v13 a
    JOIN public.global_cbl_definitions d ON d.definition_key = a.definition_key
    JOIN public.cbl_source_entries se ON se.list_id = a.cbl_source_list_id
    WHERE a.cbl_source_list_id IS NOT NULL
      AND se.external_issue_identity_id IS NULL
      AND NOT EXISTS (
          SELECT 1 FROM public.global_cbl_definition_unresolved_references ur
          WHERE ur.definition_id = d.id
            AND ur."position" = se."position"
            AND ur.series_name IS NOT DISTINCT FROM se.series_name
            AND ur.issue_number IS NOT DISTINCT FROM se.issue_number
            AND ur.external_series_identity_id IS NOT DISTINCT FROM se.external_series_identity_id
      );
END $$;
