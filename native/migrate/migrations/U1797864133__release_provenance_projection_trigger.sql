-- Keep the typed release provenance tables in step with every writer (#7645).
--
-- The Rust release API dual-writes the legacy JSON column and the typed
-- tables. The production release writer does not use that API. It runs the
-- direct-Neon publisher from the Rotisserie overlay, which inserts into
-- releases and sets only provenance_json. Without this trigger, every release
-- that publisher writes after the deploy would read back with empty
-- provenance, and the typed tables would fall behind the JSON column.
--
-- The trigger projects the JSON object into the typed tables whenever a row is
-- inserted or its provenance_json changes. The projection replaces the whole
-- typed row: deleting release_provenance cascades to every child row, so a
-- shorter or empty array cannot leave old positions behind. The Rust dual
-- write runs after its own JSON write in the same transaction and replaces the
-- same rows with the same values, so the two writers agree.
--
-- A JSON value that does not fit the typed shape invalidates any prior
-- projection. Warn but keep the source row so an outside writer can publish the
-- release without readers receiving stale typed data. The Rust API already
-- refuses such a value with a 422.

CREATE FUNCTION public.release_provenance_is_valid(p jsonb)
RETURNS boolean
LANGUAGE sql
STABLE
AS $release_provenance_is_valid$
    SELECT CASE
        WHEN p IS NULL OR jsonb_typeof(p) <> 'object' THEN false
        ELSE NOT EXISTS (
            SELECT 1
            FROM jsonb_each(p) AS entry(key, value)
            WHERE NOT (
                (entry.key = 'classification' AND (
                    jsonb_typeof(entry.value) = 'null'
                    OR (
                        jsonb_typeof(entry.value) = 'string'
                        AND entry.value #>> '{}' IN ('public', 'internal')
                    )
                ))
                OR (
                    entry.key IN (
                        'classification_reason', 'reason', 'reader_reachable_path',
                        'user_visible_evidence', 'readers_benefit', 'source',
                        'source_path', 'source_checksum', 'importer_version',
                        'raw_source', 'source_merge_sha'
                    )
                    AND jsonb_typeof(entry.value) IN ('string', 'null')
                )
                OR (
                    entry.key = 'reader_reachable'
                    AND jsonb_typeof(entry.value) IN ('boolean', 'null')
                )
                OR (
                    entry.key = 'source_date'
                    AND (
                        jsonb_typeof(entry.value) = 'null'
                        OR (
                            jsonb_typeof(entry.value) = 'string'
                            AND (entry.value #>> '{}') ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$'
                            AND pg_input_is_valid(entry.value #>> '{}', 'date')
                        )
                    )
                )
                OR (
                    entry.key IN ('source_order', 'source_pr_number', 'linked_issue')
                    AND (
                        jsonb_typeof(entry.value) = 'null'
                        OR (
                            jsonb_typeof(entry.value) = 'number'
                            AND (entry.value #>> '{}') ~ '^-?[0-9]+$'
                            AND pg_input_is_valid(entry.value #>> '{}', 'bigint')
                        )
                    )
                )
                OR (
                    entry.key IN ('inspected_issue_numbers', 'linked_issues', 'closes')
                    AND (
                        jsonb_typeof(entry.value) = 'null'
                        OR CASE
                            WHEN jsonb_typeof(entry.value) = 'array' THEN NOT EXISTS (
                                SELECT 1
                                FROM jsonb_array_elements(entry.value) AS item(value)
                                WHERE jsonb_typeof(item.value) <> 'number'
                                   OR (item.value #>> '{}') !~ '^-?[0-9]+$'
                                   OR NOT pg_input_is_valid(item.value #>> '{}', 'bigint')
                            )
                            ELSE false
                        END
                    )
                )
                OR (
                    entry.key IN (
                        'scope_fences', 'contradicting_evidence', 'changed_files',
                        'internal_engineering_terms'
                    )
                    AND (
                        jsonb_typeof(entry.value) = 'null'
                        OR CASE
                            WHEN jsonb_typeof(entry.value) = 'array' THEN NOT EXISTS (
                                SELECT 1
                                FROM jsonb_array_elements(entry.value) AS item(value)
                                WHERE jsonb_typeof(item.value) <> 'string'
                            )
                            ELSE false
                        END
                    )
                )
            )
        )
    END
$release_provenance_is_valid$;

CREATE FUNCTION public.release_provenance_project(target integer, p jsonb)
RETURNS void
LANGUAGE plpgsql
AS $release_provenance_project$
BEGIN
    DELETE FROM public.release_provenance WHERE release_id = target;

    INSERT INTO public.release_provenance (
        release_id, classification, classification_reason, reason,
        reader_reachable, reader_reachable_path, user_visible_evidence,
        readers_benefit, source, source_path, source_date, source_checksum,
        source_order, importer_version, raw_source,
        provenance_source_pr_number, provenance_source_merge_sha, linked_issue,
        present_keys, null_keys
    )
    VALUES (
        target,
        p ->> 'classification',
        p ->> 'classification_reason',
        p ->> 'reason',
        CASE WHEN jsonb_typeof(p -> 'reader_reachable') = 'boolean'
             THEN (p ->> 'reader_reachable')::boolean END,
        p ->> 'reader_reachable_path',
        p ->> 'user_visible_evidence',
        p ->> 'readers_benefit',
        p ->> 'source',
        p ->> 'source_path',
        CASE WHEN jsonb_typeof(p -> 'source_date') = 'string'
             THEN (p ->> 'source_date')::date END,
        p ->> 'source_checksum',
        CASE WHEN jsonb_typeof(p -> 'source_order') = 'number'
             THEN (p ->> 'source_order')::bigint END,
        p ->> 'importer_version',
        p ->> 'raw_source',
        CASE WHEN jsonb_typeof(p -> 'source_pr_number') = 'number'
             THEN (p ->> 'source_pr_number')::bigint END,
        p ->> 'source_merge_sha',
        CASE WHEN jsonb_typeof(p -> 'linked_issue') = 'number'
             THEN (p ->> 'linked_issue')::bigint END,
        ARRAY(SELECT key FROM jsonb_object_keys(p) AS key ORDER BY key),
        ARRAY(
            SELECT key
            FROM jsonb_object_keys(p) AS key
            WHERE p -> key = 'null'::jsonb
            ORDER BY key
        )
    );

    INSERT INTO public.release_inspected_issue_numbers (release_id, position, issue_number)
    SELECT target, (item.position - 1)::integer, (item.value #>> '{}')::bigint
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> 'inspected_issue_numbers') = 'array'
             THEN p -> 'inspected_issue_numbers' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);

    INSERT INTO public.release_scope_fences (release_id, position, fence)
    SELECT target, (item.position - 1)::integer, item.value #>> '{}'
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> 'scope_fences') = 'array'
             THEN p -> 'scope_fences' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);

    INSERT INTO public.release_contradicting_evidence (release_id, position, evidence)
    SELECT target, (item.position - 1)::integer, item.value #>> '{}'
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> 'contradicting_evidence') = 'array'
             THEN p -> 'contradicting_evidence' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);

    INSERT INTO public.release_linked_issues (release_id, relation, position, github_issue_number)
    SELECT target, relation.name, (item.position - 1)::integer, (item.value #>> '{}')::bigint
    FROM (VALUES ('linked', 'linked_issues'), ('closes', 'closes')) AS relation(name, json_key)
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> relation.json_key) = 'array'
             THEN p -> relation.json_key ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);

    INSERT INTO public.release_changed_files (release_id, position, path)
    SELECT target, (item.position - 1)::integer, item.value #>> '{}'
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> 'changed_files') = 'array'
             THEN p -> 'changed_files' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);

    INSERT INTO public.release_internal_terms (release_id, position, term)
    SELECT target, (item.position - 1)::integer, item.value #>> '{}'
    FROM jsonb_array_elements(
        CASE WHEN jsonb_typeof(p -> 'internal_engineering_terms') = 'array'
             THEN p -> 'internal_engineering_terms' ELSE '[]'::jsonb END
    ) WITH ORDINALITY AS item(value, position);
END
$release_provenance_project$;

CREATE FUNCTION public.releases_project_provenance()
RETURNS trigger
LANGUAGE plpgsql
AS $releases_project_provenance$
DECLARE
    p jsonb := NEW.provenance_json::jsonb;
BEGIN
    IF TG_OP = 'UPDATE' AND p IS NOT DISTINCT FROM OLD.provenance_json::jsonb THEN
        RETURN NULL;
    END IF;
    IF NOT public.release_provenance_is_valid(p) THEN
        DELETE FROM public.release_provenance WHERE release_id = NEW.id;
        RAISE WARNING
            'release provenance projection cleared: release % has provenance_json that does not fit the typed shape',
            NEW.id;
        RETURN NULL;
    END IF;
    PERFORM public.release_provenance_project(NEW.id, p);
    RETURN NULL;
END
$releases_project_provenance$;

CREATE TRIGGER trg_releases_project_provenance
AFTER INSERT OR UPDATE OF provenance_json ON public.releases
FOR EACH ROW
EXECUTE FUNCTION public.releases_project_provenance();
