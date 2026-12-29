-- Fix creator role parsing in comicvine_normalize: role may be a JSON array
-- (legacy JSON path accepted arrays) as well as a comma-separated string.
-- Replaces the function with the same logic plus array-role handling, then
-- re-normalizes existing ComicVine identities so typed rows match.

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
            element.value -> 'role' AS role_value,
            (lists.kind = 'person') AS is_person,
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
            CASE
                WHEN NOT entries.is_person THEN ARRAY[NULL::text]
                WHEN json_typeof(entries.role_value) = 'array' THEN
                    COALESCE(
                        (SELECT array_agg(p2)
                         FROM json_array_elements(entries.role_value) AS rv(v)
                         CROSS JOIN LATERAL unnest(
                             string_to_array(
                                 CASE WHEN json_typeof(rv.v) = 'string' THEN rv.v #>> '{}' ELSE '' END,
                                 ','
                             )
                         ) AS p2),
                        ARRAY[NULL::text]
                    )
                WHEN json_typeof(entries.role_value) = 'string' THEN
                    CASE
                        WHEN btrim(entries.role_value #>> '{}') = '' THEN ARRAY[NULL::text]
                        ELSE string_to_array(entries.role_value #>> '{}', ',')
                    END
                ELSE ARRAY[NULL::text]
            END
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
-- identities stored before this deploy are re-normalized: credit entries whose
-- role is a JSON array were split by the old function into garbage fragments
-- (e.g. `creator:["writer"`), and only a rerun replaces those wrong role rows
-- with the correct ones. A rerun replaces the identity's typed rows, so this
-- is idempotent and changes no archive row. Oldest identity first, matching
-- the #7577 backfill order.
--
-- The refill re-runs comicvine_normalize once per stored issue identity and
-- scales with the identity table. U1798311607 leaves a 30s session
-- statement_timeout in effect that is never reset, which cancels the refill
-- partway through on a large table. Lift the cap for this migration's
-- transaction only; SET LOCAL reverts when the migration commits. Lock waits
-- stay bounded by the inherited lock_timeout.
SET LOCAL statement_timeout = 0;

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
        'comicvine array roles: % ComicVine issue identities re-normalized with array-role credit parsing',
        refilled;
END;
$$;
