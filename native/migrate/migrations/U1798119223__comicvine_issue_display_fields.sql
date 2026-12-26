-- #7881 (part of #7583, #7575): three values the exact-issue intelligence
-- reader (#7881) needs from the typed tables had no typed home. The reader
-- cutover cannot read the archive `metadata_json` for them (the issue's
-- acceptance keeps archive reads to the freshness checks), and the blocked
-- handoff of 2026-12-23 named exactly these as the typed-schema lane's work:
--
-- * The issue identity's own provider publisher. The reader resolves a
--   publisher from the owned thread's confirmed series, and falls back to the
--   issue identity's own `publisher` (an object's `name`, else the text) when
--   no matching series exists. `comicvine_issues` now stores that value.
-- * The issue's embedded volume display name. The reader projects the volume
--   name stored on the issue itself (`volume.name`, else the legacy
--   `volume_name` key). That embedded name is not the canonical
--   `comicvine_volumes.name` of a series identity, so it needs its own column.
-- * The provider ordinal of an issue's credited entities. The reader caps
--   each discovery group at 10 entities and orders them by the order the
--   provider first listed them. `comicvine_issue_entities` is a set, so the
--   first-seen position of each (kind, ComicVine id) is stored as `ordinal`.
--
-- One code path: `comicvine_normalize` stays the only mapping from the
-- archived provider JSON to the typed tables. This migration adds the columns,
-- extends that function to fill them, refills every existing ComicVine issue
-- identity through the same function, and then makes `ordinal` NOT NULL. The
-- refill only rewrites typed rows; it changes no archive row, matching the
-- additive rule of #7577.
--
-- Mapping rules for the new values (the reader parity of #7881 defines them):
-- * `volume_name`: `volume.name` when `volume` is an object, else the
--   `volume_name` key. Blank or missing is NULL.
-- * `publisher_name`: `publisher.name` when `publisher` is an object, else
--   the `publisher` text (a number renders as its text). Blank is NULL.
-- * `ordinal`: the position of an entity's first credit in the provider's
--   credit stream for the issue: the normalize lists in their stored order
--   (for example `creator_credits`, then `person_credits`, then the raw
--   provider list), each entry at its position within its list. Every role
--   row of one entity carries the same ordinal.

ALTER TABLE public.comicvine_issues
    ADD COLUMN volume_name text,
    ADD COLUMN publisher_name text;

COMMENT ON COLUMN public.comicvine_issues.volume_name IS
    'The issue''s own embedded volume display name (volume.name, else volume_name); not the canonical comicvine_volumes.name';
COMMENT ON COLUMN public.comicvine_issues.publisher_name IS
    'The issue identity''s own provider publisher (publisher.name object, else publisher text); the reader''s issue-only fallback';

ALTER TABLE public.comicvine_issue_entities
    ADD COLUMN ordinal integer;

COMMENT ON COLUMN public.comicvine_issue_entities.ordinal IS
    'First-seen position in the provider credit stream, or deterministic entity order for pre-existing non-issue links; shared by every role row';

CREATE OR REPLACE FUNCTION public.comicvine_normalize(identity_id bigint)
RETURNS boolean
LANGUAGE plpgsql
AS $$
DECLARE
    identity record;
    found_identity boolean;
    meta json;
    raw json;
    cv_id bigint;
    sizes text[] := ARRAY[
        'original_url', 'super_url', 'screen_large_url', 'medium_url',
        'screen_url', 'small_url', 'thumb_url', 'tiny_url', 'icon_url'
    ];
    candidates text[];
    credits jsonb;
BEGIN
    -- A plain record, not `%ROWTYPE`: the type resolves when the function
    -- runs, so a schema dump can create the function before the table.
    SELECT id, provider, entity_type, external_id, metadata_json
    INTO identity
    FROM public.external_identities
    WHERE id = identity_id;
    found_identity := FOUND;

    -- Clear this identity's typed rows first: a rerun, a changed id or a
    -- row that is no longer ComicVine starts from nothing.
    DELETE FROM public.comicvine_issue_entities
    WHERE issue_external_identity_id = identity_id;
    DELETE FROM public.comicvine_issues WHERE external_identity_id = identity_id;
    DELETE FROM public.comicvine_volumes WHERE external_identity_id = identity_id;

    IF NOT found_identity THEN
        RETURN true;
    END IF;
    IF identity.provider <> 'comicvine' THEN
        RETURN true;
    END IF;

    IF identity.external_id !~ '^\s*(\d+-)?\d{1,18}\s*$' THEN
        RETURN false;
    END IF;
    cv_id := substring(btrim(identity.external_id) FROM '(\d+)$')::bigint;

    meta := CASE WHEN json_typeof(identity.metadata_json) = 'object'
                 THEN identity.metadata_json ELSE '{}'::json END;
    raw := CASE WHEN json_typeof(meta -> 'raw_provider_payload') = 'object'
                THEN meta -> 'raw_provider_payload' ELSE '{}'::json END;

    IF identity.entity_type = 'series' THEN
        candidates := ARRAY[NULLIF(btrim(meta ->> 'image_url'), '')]
            || ARRAY(
                SELECT NULLIF(btrim(meta #>> ARRAY['image', size]), '')
                FROM unnest(sizes) WITH ORDINALITY AS s(size, ord)
                ORDER BY ord
            );

        INSERT INTO public.comicvine_volumes (
            external_identity_id, comicvine_id, name, start_year,
            publisher_comicvine_id, publisher_name, issue_count, image_url,
            site_url
        )
        VALUES (
            identity.id,
            cv_id,
            NULLIF(btrim(meta ->> 'name'), ''),
            public.comicvine_safe_int4(meta ->> 'start_year'),
            COALESCE(
                public.comicvine_safe_int(meta ->> 'publisher_id'),
                CASE WHEN json_typeof(meta -> 'publisher') = 'object'
                     THEN public.comicvine_safe_int(meta #>> '{publisher,id}')
                END
            ),
            COALESCE(
                NULLIF(btrim(meta ->> 'publisher_name'), ''),
                CASE WHEN json_typeof(meta -> 'publisher') = 'object'
                     THEN NULLIF(btrim(meta #>> '{publisher,name}'), '')
                     WHEN json_typeof(meta -> 'publisher') = 'string'
                     THEN NULLIF(btrim(meta ->> 'publisher'), '')
                     END
            ),
            public.comicvine_safe_int4(meta ->> 'count_of_issues'),
            (SELECT candidate
             FROM unnest(candidates) WITH ORDINALITY AS u(candidate, ord)
             WHERE public.comicvine_safe_cover(candidate)
             ORDER BY ord LIMIT 1),
            NULLIF(btrim(meta ->> 'site_detail_url'), '')
        ) ON CONFLICT (comicvine_id) DO NOTHING;
        RETURN FOUND;
    END IF;

    IF identity.entity_type <> 'issue' THEN
        RETURN true;
    END IF;

    -- The exact candidate order of `cover_sql` in issue_cover.rs.
    candidates := ARRAY[
            NULLIF(btrim(meta ->> 'image_url'), ''),
            NULLIF(btrim(meta ->> 'primary_image'), '')
        ]
        || ARRAY(
            SELECT NULLIF(btrim(meta #>> ARRAY['image', size]), '')
            FROM unnest(sizes) WITH ORDINALITY AS s(size, ord)
            ORDER BY ord
        )
        || ARRAY(
            SELECT NULLIF(btrim(meta #>> ARRAY['raw_provider_payload', 'image', size]), '')
            FROM unnest(sizes) WITH ORDINALITY AS s(size, ord)
            ORDER BY ord
        )
        || ARRAY[
            NULLIF(btrim(meta #>> '{raw_provider_payload,image_url}'), ''),
            NULLIF(btrim(meta #>> '{raw_provider_payload,primary_image}'), ''),
            NULLIF(btrim(meta ->> 'cover_image_url'), '')
        ];

    INSERT INTO public.comicvine_issues (
        external_identity_id, comicvine_id, volume_comicvine_id, issue_number,
        name, cover_date, store_date, cover_image_url, site_url, description,
        volume_name, publisher_name
    )
    VALUES (
        identity.id,
        cv_id,
        COALESCE(
            public.comicvine_safe_int(meta ->> 'volume_id'),
            public.comicvine_safe_int(meta #>> '{volume,id}'),
            public.comicvine_safe_int(raw #>> '{volume,id}')
        ),
        COALESCE(
            NULLIF(btrim(meta ->> 'issue_number'), ''),
            NULLIF(btrim(raw ->> 'issue_number'), '')
        ),
        COALESCE(
            NULLIF(btrim(meta ->> 'name'), ''),
            NULLIF(btrim(raw ->> 'name'), '')
        ),
        COALESCE(
            public.comicvine_safe_date(meta ->> 'cover_date'),
            public.comicvine_safe_date(raw ->> 'cover_date')
        ),
        COALESCE(
            public.comicvine_safe_date(meta ->> 'store_date'),
            public.comicvine_safe_date(raw ->> 'store_date')
        ),
        (SELECT candidate
         FROM unnest(candidates) WITH ORDINALITY AS u(candidate, ord)
         WHERE public.comicvine_safe_cover(candidate)
         ORDER BY ord LIMIT 1),
        COALESCE(
            NULLIF(btrim(meta ->> 'site_detail_url'), ''),
            NULLIF(btrim(raw ->> 'site_detail_url'), '')
        ),
        COALESCE(
            NULLIF(btrim(meta ->> 'description'), ''),
            NULLIF(btrim(raw ->> 'description'), '')
        ),
        -- The issue's own embedded volume display name: `volume.name` when
        -- the volume is an object, else the legacy `volume_name` key.
        CASE WHEN json_typeof(meta -> 'volume') = 'object'
             THEN NULLIF(btrim(meta #>> '{volume,name}'), '')
             ELSE NULLIF(btrim(meta ->> 'volume_name'), '')
        END,
        -- The issue identity's own provider publisher: `publisher.name` when
        -- the publisher is an object, else the `publisher` text.
        CASE WHEN json_typeof(meta -> 'publisher') = 'object'
             THEN NULLIF(btrim(meta #>> '{publisher,name}'), '')
             ELSE NULLIF(btrim(meta ->> 'publisher'), '')
        END
    ) ON CONFLICT (comicvine_id) DO NOTHING;
    IF NOT FOUND THEN
        -- Its raw identity survives, but a losing alias cannot own links.
        RETURN false;
    END IF;

    -- Every credit list, one row per entry and role. `list_ord` keeps the
    -- stored list order; `ord` the position inside one list.
    WITH lists(list_ord, kind, payload) AS (
        VALUES
            (1, 'person', meta -> 'creator_credits'),
            (2, 'person', meta -> 'person_credits'),
            (3, 'person', raw -> 'person_credits'),
            (4, 'character', meta -> 'character_credits'),
            (5, 'character', meta -> 'characters'),
            (6, 'character', raw -> 'character_credits'),
            (7, 'character', raw -> 'characters'),
            (8, 'team', meta -> 'team_credits'),
            (9, 'team', meta -> 'teams'),
            (10, 'team', raw -> 'team_credits'),
            (11, 'team', raw -> 'teams'),
            (12, 'story_arc', meta -> 'story_arc_credits'),
            (13, 'story_arc', meta -> 'story_arcs'),
            (14, 'story_arc', raw -> 'story_arc_credits'),
            (15, 'story_arc', raw -> 'story_arcs'),
            (16, 'location', meta -> 'location_credits'),
            (17, 'location', raw -> 'location_credits')
    ),
    entries AS (
        SELECT
            lists.kind::public.comicvine_entity_kind AS kind,
            public.comicvine_safe_int(element.value ->> 'id') AS comicvine_id,
            btrim(element.value ->> 'name') AS name,
            NULLIF(btrim(element.value ->> 'site_detail_url'), '') AS site_url,
            CASE WHEN lists.kind = 'person'
                 THEN NULLIF(btrim(element.value ->> 'role'), '')
            END AS roles,
            lists.list_ord,
            element.ord
        FROM lists
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(lists.payload) = 'array'
                 THEN lists.payload ELSE '[]'::json END
        ) WITH ORDINALITY AS element(value, ord)
        WHERE json_typeof(element.value) = 'object'
          AND public.comicvine_safe_int(element.value ->> 'id') IS NOT NULL
          AND NULLIF(btrim(element.value ->> 'name'), '') IS NOT NULL
    ),
    -- The first-seen position of each entity in the provider's credit stream:
    -- the smallest stream position across every list that credits it. Ties
    -- cannot occur: one entry of one list holds one stream position.
    first_ordinals AS (
        SELECT kind, comicvine_id, min(stream_pos)::integer AS ordinal
        FROM (
            SELECT kind, comicvine_id,
                   row_number() OVER (PARTITION BY kind ORDER BY list_ord, ord)
                       AS stream_pos
            FROM entries
        ) ranked
        GROUP BY kind, comicvine_id
    ),
    credit_rows AS (
        SELECT entries.kind, entries.comicvine_id, entries.name,
               entries.site_url, NULLIF(lower(btrim(piece)), '') AS role,
               first_ordinals.ordinal
        FROM entries
        JOIN first_ordinals
          ON first_ordinals.kind = entries.kind
         AND first_ordinals.comicvine_id = entries.comicvine_id
        CROSS JOIN LATERAL unnest(
            COALESCE(string_to_array(entries.roles, ','), ARRAY[NULL::text])
        ) AS pieces(piece)
    )
    SELECT COALESCE(jsonb_agg(to_jsonb(credit_rows)), '[]'::jsonb)
    INTO credits
    FROM credit_rows;

    IF credits = '[]'::jsonb THEN
        RETURN true;
    END IF;

    -- One entity row per ComicVine id. A changed name or a new link updates
    -- the row; an unchanged row is not written again.
    INSERT INTO public.comicvine_entities (kind, comicvine_id, name, site_url)
    SELECT DISTINCT ON (kind, comicvine_id) kind, comicvine_id, name, site_url
    FROM jsonb_to_recordset(credits) AS c(
        kind public.comicvine_entity_kind, comicvine_id bigint, name text,
        site_url text, role text, ordinal integer
    )
    ORDER BY kind, comicvine_id, site_url NULLS LAST, name
    ON CONFLICT (kind, comicvine_id) DO UPDATE
        SET name = EXCLUDED.name,
            site_url = COALESCE(EXCLUDED.site_url, public.comicvine_entities.site_url)
        WHERE public.comicvine_entities.name IS DISTINCT FROM EXCLUDED.name
           OR (EXCLUDED.site_url IS NOT NULL
               AND public.comicvine_entities.site_url IS DISTINCT FROM EXCLUDED.site_url);

    -- A role list such as "writer, " leaves a blank piece: the blank piece
    -- is kept only when the credit has no named role at all.
    INSERT INTO public.comicvine_issue_entities
        (issue_external_identity_id, kind, comicvine_id, role, ordinal)
    SELECT DISTINCT identity.id, c.kind, c.comicvine_id, c.role, c.ordinal
    FROM jsonb_to_recordset(credits) AS c(
        kind public.comicvine_entity_kind, comicvine_id bigint, name text,
        site_url text, role text, ordinal integer
    )
    WHERE c.role IS NOT NULL
       OR NOT EXISTS (
           SELECT 1
           FROM jsonb_to_recordset(credits) AS named(
               kind public.comicvine_entity_kind, comicvine_id bigint, role text
           )
           WHERE named.kind = c.kind
             AND named.comicvine_id = c.comicvine_id
             AND named.role IS NOT NULL
       );

    RETURN true;
END;
$$;

-- Refill every existing ComicVine issue identity through the same function so
-- the new columns are filled for the rows that already exist. A rerun replaces
-- the identity's typed rows, so this is idempotent and changes no archive row.
-- Oldest identity first, matching the #7577 backfill order.
DO $$
DECLARE
    refilled bigint;
BEGIN
    SELECT count(*) INTO refilled
    FROM (
        SELECT public.comicvine_normalize(id)
        FROM public.external_identities
        WHERE provider = 'comicvine' AND entity_type = 'issue'
        ORDER BY id
    ) AS run;

    RAISE NOTICE
        'comicvine display fields: % ComicVine issue identities refilled with volume_name, publisher_name and entity ordinals',
        refilled;
END;
$$;

-- Existing links can also belong to series identities (the FK references
-- external_identities, not comicvine_issues). Those links are not refilled
-- above, and their provider position is unavailable. Preserve every link
-- with a stable ordinal per kind and entity, shared by all roles.
WITH remaining AS (
    SELECT issue_external_identity_id, kind, comicvine_id,
           dense_rank() OVER (
               PARTITION BY issue_external_identity_id, kind
               ORDER BY comicvine_id
           )::integer AS ordinal
    FROM public.comicvine_issue_entities
    WHERE ordinal IS NULL
)
UPDATE public.comicvine_issue_entities AS link
SET ordinal = remaining.ordinal
FROM remaining
WHERE link.issue_external_identity_id = remaining.issue_external_identity_id
  AND link.kind = remaining.kind
  AND link.comicvine_id = remaining.comicvine_id
  AND link.ordinal IS NULL;

-- New links must supply an ordinal explicitly.
ALTER TABLE public.comicvine_issue_entities
    ALTER COLUMN ordinal SET NOT NULL;
