-- #7577 (part of #7575): fill the ComicVine typed tables from
-- `external_identities.metadata_json`, at write time and once for the rows
-- that already exist.
--
-- One code path: `comicvine_normalize(identity_id)` is the only mapping from
-- the archived provider JSON to the typed tables. The trigger below calls it
-- after every write to a ComicVine identity, so the 13 Rust writers need no
-- change. The backfill at the end calls the same function once per row.
--
-- Additive step only (owner rule, 2026-12-20): this migration creates a
-- function, a trigger and rows in the four empty tables from #7576. It does
-- not change, update or delete any existing row of any older table.
-- `metadata_json` stays as the archive and keeps every write, so the
-- trigger is the dual write. Nothing is dropped, so no drop step follows.
--
-- Mapping rules (every variant seen in production on 2026-12-21):
-- * ComicVine id: the digits of `external_id`, with an optional `4000-` or
--   `4050-` style prefix removed.
-- * Issue volume: `volume_id`, else `volume.id`, else the raw provider
--   `volume.id`.
-- * Cover: the first safe value in the exact order of `cover_sql` in
--   `roll-service/src/issue_cover.rs` (top level `image_url` and
--   `primary_image`, then `image.<size>`, then the raw provider
--   `image.<size>`, `image_url` and `primary_image`, then
--   `cover_image_url`), with the same safe-scheme guard.
-- * Dates: `store_date` and `cover_date`. A blank or invalid value is NULL,
--   never an error.
-- * Credits: union of `creator_credits`, `person_credits` and the raw
--   provider `person_credits`. An entry needs a numeric id and a non-blank
--   name. The role splits on commas into one row per role, trimmed and
--   lower case. A credit with no role keeps one row with a NULL role.
-- * Characters, teams, story arcs and locations: `character_credits` /
--   `characters`, `team_credits` / `teams`, `story_arc_credits` /
--   `story_arcs` and `location_credits`, plus the same lists in the raw
--   provider payload, with a NULL role.
-- * Volumes (`entity_type = 'series'`): `name`, `start_year` (text or
--   number), publisher from `publisher_id` / `publisher_name` or the
--   `publisher` object or text, `count_of_issues`, cover image from
--   `image_url` then `image.<size>`, and `site_detail_url`.
-- * Rerunning replaces the identity's typed rows, so it is idempotent.
-- * An identity that cannot map returns false and gets no typed row. The
--   trigger never stops a write.

CREATE FUNCTION public.comicvine_safe_date(value text)
RETURNS date
LANGUAGE plpgsql
IMMUTABLE
AS $$
BEGIN
    IF value IS NULL OR value !~ '^\s*\d{4}-\d{2}-\d{2}\s*$' THEN
        RETURN NULL;
    END IF;
    RETURN btrim(value)::date;
EXCEPTION
    WHEN datetime_field_overflow OR invalid_datetime_format THEN
        RETURN NULL;
END;
$$;

CREATE FUNCTION public.comicvine_safe_int(value text)
RETURNS bigint
LANGUAGE sql
IMMUTABLE
AS $$
    SELECT CASE
        WHEN value ~ '^\s*\d{1,18}\s*$' THEN btrim(value)::bigint
        WHEN value ~ '^\s*\d{1,18}\.0+\s*$' THEN split_part(btrim(value), '.', 1)::bigint
        ELSE NULL
    END
$$;

-- Volume counters are int4, unlike ComicVine identity fields. Do not narrow
-- a parsed bigint until it fits the destination column.
CREATE FUNCTION public.comicvine_safe_int4(value text)
RETURNS integer
LANGUAGE sql
IMMUTABLE
AS $$
    SELECT CASE WHEN n BETWEEN 0 AND 2147483647 THEN n::integer END
    FROM public.comicvine_safe_int(value) AS parsed(n)
$$;

-- The safe-scheme guard of `SAFE_COVER_SQL_PREDICATE` in issue_cover.rs.
CREATE FUNCTION public.comicvine_safe_cover(candidate text)
RETURNS boolean
LANGUAGE sql
IMMUTABLE
AS $$
    SELECT (candidate ~* '^https?://' AND candidate !~ '[[:space:][:cntrl:]]')
        OR (candidate ~* '^blob:' AND candidate !~ '[[:space:][:cntrl:]]')
        OR (candidate ~* '^data:image/[a-z0-9][a-z0-9.+-]*[;,]'
            AND candidate !~ '[[:cntrl:]]')
        OR (candidate !~* '^[a-z][a-z0-9+.-]*:'
            AND candidate !~ '[[:space:][:cntrl:]]'
            AND left(candidate, 1) <> chr(92))
$$;

CREATE FUNCTION public.comicvine_normalize(identity_id bigint)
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
        name, cover_date, store_date, cover_image_url, site_url, description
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
        )
    ) ON CONFLICT (comicvine_id) DO NOTHING;
    IF NOT FOUND THEN
        -- Its raw identity survives, but a losing alias cannot own links.
        RETURN false;
    END IF;

    -- Every credit list, one row per entry and role.
    WITH lists(kind, payload) AS (
        VALUES
            ('person', meta -> 'creator_credits'),
            ('person', meta -> 'person_credits'),
            ('person', raw -> 'person_credits'),
            ('character', meta -> 'character_credits'),
            ('character', meta -> 'characters'),
            ('character', raw -> 'character_credits'),
            ('character', raw -> 'characters'),
            ('team', meta -> 'team_credits'),
            ('team', meta -> 'teams'),
            ('team', raw -> 'team_credits'),
            ('team', raw -> 'teams'),
            ('story_arc', meta -> 'story_arc_credits'),
            ('story_arc', meta -> 'story_arcs'),
            ('story_arc', raw -> 'story_arc_credits'),
            ('story_arc', raw -> 'story_arcs'),
            ('location', meta -> 'location_credits'),
            ('location', raw -> 'location_credits')
    ),
    entries AS (
        SELECT
            lists.kind::public.comicvine_entity_kind AS kind,
            public.comicvine_safe_int(element.value ->> 'id') AS comicvine_id,
            btrim(element.value ->> 'name') AS name,
            NULLIF(btrim(element.value ->> 'site_detail_url'), '') AS site_url,
            CASE WHEN lists.kind = 'person'
                 THEN NULLIF(btrim(element.value ->> 'role'), '')
            END AS roles
        FROM lists
        CROSS JOIN LATERAL json_array_elements(
            CASE WHEN json_typeof(lists.payload) = 'array'
                 THEN lists.payload ELSE '[]'::json END
        ) AS element(value)
        WHERE json_typeof(element.value) = 'object'
          AND public.comicvine_safe_int(element.value ->> 'id') IS NOT NULL
          AND NULLIF(btrim(element.value ->> 'name'), '') IS NOT NULL
    ),
    credit_rows AS (
        SELECT entries.kind, entries.comicvine_id, entries.name,
               entries.site_url, NULLIF(lower(btrim(piece)), '') AS role
        FROM entries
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
        site_url text, role text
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
        (issue_external_identity_id, kind, comicvine_id, role)
    SELECT DISTINCT identity.id, c.kind, c.comicvine_id, c.role
    FROM jsonb_to_recordset(credits) AS c(
        kind public.comicvine_entity_kind, comicvine_id bigint, name text,
        site_url text, role text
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

CREATE FUNCTION public.comicvine_normalize_trigger()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.provider = 'comicvine'
       OR (TG_OP = 'UPDATE' AND OLD.provider = 'comicvine') THEN
        PERFORM public.comicvine_normalize(NEW.id);
    END IF;
    RETURN NULL;
END;
$$;

CREATE TRIGGER trg_external_identities_comicvine_normalize
    AFTER INSERT OR UPDATE OF metadata_json, external_id, entity_type, provider
    ON public.external_identities
    FOR EACH ROW
    EXECUTE FUNCTION public.comicvine_normalize_trigger();

-- One-time backfill through the same function, oldest identity first. An
-- identity whose external_id is not a ComicVine id, or that repeats the
-- ComicVine id of an older identity, gets no typed row: the older identity
-- owns that id. Its JSON stays in `metadata_json`. The count is reported.
-- Production had none of either on 2026-12-21.
DO $$
DECLARE
    skipped bigint;
    mapped bigint;
BEGIN
    SELECT count(*) FILTER (WHERE NOT ok), count(*) FILTER (WHERE ok)
    INTO skipped, mapped
    FROM (
        SELECT public.comicvine_normalize(id) AS ok
        FROM public.external_identities
        WHERE provider = 'comicvine'
        ORDER BY id
    ) AS run;

    RAISE NOTICE
        'comicvine normalize: % ComicVine identities copied, % skipped (not a ComicVine id, or a repeat of an older identity''s ComicVine id)',
        mapped, skipped;
END;
$$;
