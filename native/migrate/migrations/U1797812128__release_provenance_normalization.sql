-- Normalize releases.provenance_json into typed columns and child tables (#7645).
--
-- Step 1 of 2: additive only. Nothing here drops, updates or deletes an
-- existing releases row. The legacy JSON column stays authoritative for
-- rollback while the application dual-writes both shapes; the drop issue
-- removes the column and the dual write after every reader is cut over.
--
-- Every release gets one release_provenance row, even when its JSON is `{}`.
-- present_keys/null_keys preserve the exact legacy object shape (an absent
-- key, an explicit null and an empty list are different JSON values) while
-- the values themselves live in typed columns and child tables. Both are
-- transitional metadata for the unchanged API wire contract and disappear
-- with the drop issue.
--
-- Backfill is set-based and idempotent: INSERT ... SELECT ... ON CONFLICT DO
-- NOTHING. Re-running the copy statements inserts nothing new and never
-- rewrites a row the application already dual-wrote.

DO $release_provenance_guard$
DECLARE
    malformed bigint;
    first_release_id integer;
BEGIN
    SELECT count(*), min(r.id)
    INTO malformed, first_release_id
    FROM public.releases r
    CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
    WHERE CASE
        WHEN jsonb_typeof(parsed.p) <> 'object' THEN true
        ELSE EXISTS (
            SELECT 1
            FROM jsonb_each(parsed.p) AS entry(key, value)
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
    END;

    IF malformed > 0 THEN
        RAISE EXCEPTION
            'release provenance normalization: % release row(s) do not parse into the typed shape (first release id %)',
            malformed, first_release_id;
    END IF;
END
$release_provenance_guard$;

CREATE TABLE public.release_provenance (
    release_id integer PRIMARY KEY
        REFERENCES public.releases (id) ON DELETE CASCADE,
    classification text,
    classification_reason text,
    reason text,
    reader_reachable boolean,
    reader_reachable_path text,
    user_visible_evidence text,
    readers_benefit text,
    source text,
    source_path text,
    source_date date,
    source_checksum text,
    source_order bigint,
    importer_version text,
    raw_source text,
    -- The two source-identity values already live on releases. They are kept
    -- here too because they were also part of the legacy provenance object;
    -- this mirror preserves the exact old response until the drop issue.
    provenance_source_pr_number bigint,
    provenance_source_merge_sha text,
    linked_issue bigint,
    present_keys text[] NOT NULL DEFAULT ARRAY[]::text[],
    null_keys text[] NOT NULL DEFAULT ARRAY[]::text[],
    CONSTRAINT ck_release_provenance_classification
        CHECK (classification IS NULL OR classification IN ('public', 'internal')),
    CONSTRAINT ck_release_provenance_present_keys
        CHECK (
            present_keys <@ ARRAY[
                'classification', 'classification_reason', 'reason',
                'reader_reachable', 'reader_reachable_path',
                'user_visible_evidence', 'readers_benefit', 'source',
                'source_path', 'source_date', 'source_checksum', 'source_order',
                'importer_version', 'raw_source', 'source_pr_number',
                'source_merge_sha', 'internal_engineering_terms',
                'changed_files', 'linked_issues', 'linked_issue', 'closes',
                'inspected_issue_numbers', 'scope_fences',
                'contradicting_evidence'
            ]::text[]
        ),
    CONSTRAINT ck_release_provenance_null_keys
        CHECK (null_keys <@ present_keys)
);

CREATE TABLE public.release_inspected_issue_numbers (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position >= 0),
    issue_number bigint NOT NULL,
    PRIMARY KEY (release_id, position)
);

CREATE TABLE public.release_scope_fences (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position >= 0),
    fence text NOT NULL,
    PRIMARY KEY (release_id, position)
);

CREATE TABLE public.release_contradicting_evidence (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position >= 0),
    evidence text NOT NULL,
    PRIMARY KEY (release_id, position)
);

CREATE TABLE public.release_linked_issues (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    relation text NOT NULL CHECK (relation IN ('linked', 'closes')),
    position integer NOT NULL CHECK (position >= 0),
    github_issue_number bigint NOT NULL,
    PRIMARY KEY (release_id, relation, position)
);

CREATE TABLE public.release_changed_files (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position >= 0),
    path text NOT NULL,
    PRIMARY KEY (release_id, position)
);

CREATE TABLE public.release_internal_terms (
    release_id integer NOT NULL
        REFERENCES public.release_provenance (release_id) ON DELETE CASCADE,
    position integer NOT NULL CHECK (position >= 0),
    term text NOT NULL,
    PRIMARY KEY (release_id, position)
);

-- Provenance owns its child rows: replacing the 1:1 projection cascades to
-- every old array element while deleting the release still cascades through it.
-- Child lookups are always by release. The primary keys lead with release_id,
-- so each foreign key has its covering index (ADR R3). No reader filters by
-- issue number yet; add an index with the query that needs it.

INSERT INTO public.release_provenance (
    release_id,
    classification,
    classification_reason,
    reason,
    reader_reachable,
    reader_reachable_path,
    user_visible_evidence,
    readers_benefit,
    source,
    source_path,
    source_date,
    source_checksum,
    source_order,
    importer_version,
    raw_source,
    provenance_source_pr_number,
    provenance_source_merge_sha,
    linked_issue,
    present_keys,
    null_keys
)
SELECT
    r.id,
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
    ARRAY(
        SELECT key
        FROM jsonb_object_keys(p) AS key
        ORDER BY key
    ),
    ARRAY(
        SELECT key
        FROM jsonb_object_keys(p) AS key
        WHERE p -> key = 'null'::jsonb
        ORDER BY key
    )
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
ON CONFLICT (release_id) DO NOTHING;

INSERT INTO public.release_inspected_issue_numbers (release_id, position, issue_number)
SELECT r.id, (item.position - 1)::integer, (item.value #>> '{}')::bigint
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'inspected_issue_numbers') = 'array'
        THEN parsed.p -> 'inspected_issue_numbers' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'inspected_issue_numbers') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_scope_fences (release_id, position, fence)
SELECT r.id, (item.position - 1)::integer, item.value #>> '{}'
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'scope_fences') = 'array'
        THEN parsed.p -> 'scope_fences' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'scope_fences') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_contradicting_evidence (release_id, position, evidence)
SELECT r.id, (item.position - 1)::integer, item.value #>> '{}'
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'contradicting_evidence') = 'array'
        THEN parsed.p -> 'contradicting_evidence' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'contradicting_evidence') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_linked_issues (
    release_id, relation, position, github_issue_number
)
SELECT r.id, 'linked', (item.position - 1)::integer, (item.value #>> '{}')::bigint
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'linked_issues') = 'array'
        THEN parsed.p -> 'linked_issues' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'linked_issues') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_linked_issues (
    release_id, relation, position, github_issue_number
)
SELECT r.id, 'closes', (item.position - 1)::integer, (item.value #>> '{}')::bigint
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'closes') = 'array'
        THEN parsed.p -> 'closes' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'closes') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_changed_files (release_id, position, path)
SELECT r.id, (item.position - 1)::integer, item.value #>> '{}'
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'changed_files') = 'array'
        THEN parsed.p -> 'changed_files' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'changed_files') = 'array'
ON CONFLICT DO NOTHING;

INSERT INTO public.release_internal_terms (release_id, position, term)
SELECT r.id, (item.position - 1)::integer, item.value #>> '{}'
FROM public.releases r
CROSS JOIN LATERAL (SELECT r.provenance_json::jsonb AS p) AS parsed
-- A JSON null is valid here, so never hand it to the set-returning call.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(parsed.p -> 'internal_engineering_terms') = 'array'
        THEN parsed.p -> 'internal_engineering_terms' ELSE '[]'::jsonb END
)
    WITH ORDINALITY AS item(value, position)
WHERE jsonb_typeof(parsed.p -> 'internal_engineering_terms') = 'array'
ON CONFLICT DO NOTHING;
