-- Independent legacy JSON projection of the five archive fixtures. No
-- normalizer helpers: a bug copied into typed storage cannot define expected.
WITH archive AS (
    SELECT id, metadata_json AS m, metadata_json->'raw_provider_payload' AS raw
    FROM public.external_identities
    WHERE provider = 'comicvine' AND entity_type = 'issue'
      AND id BETWEEN 97577001 AND 97577005
), old AS (
    SELECT a.id, jsonb_build_array(
        (SELECT date_text::date FROM unnest(ARRAY[m->>'store_date', raw->>'store_date'])
           WITH ORDINALITY AS d(date_text, ord)
         WHERE pg_input_is_valid(date_text, 'date') ORDER BY ord LIMIT 1),
        coalesce(m->>'volume_id', m#>>'{volume,id}', raw#>>'{volume,id}')::bigint,
        -- Candidate order and safe HTTPS values in this controlled library;
        -- the raw fallback fixture deliberately has an unsafe first choice.
        (SELECT url FROM unnest(ARRAY[m->>'image_url', m->>'primary_image',
            m#>>'{image,medium_url}', raw#>>'{image,original_url}',
            raw#>>'{image,super_url}', m->>'cover_image_url'])
         WITH ORDINALITY AS image(url, ord)
         WHERE url LIKE 'https://%' ORDER BY ord LIMIT 1),
        ARRAY(SELECT DISTINCT (credit->>'id')::bigint AS person_id
              FROM (VALUES (m->'creator_credits'), (m->'person_credits'),
                           (raw->'person_credits')) AS lists(credits)
              CROSS JOIN LATERAL json_array_elements(lists.credits) AS credit
              WHERE (credit->>'id') ~ '^[0-9]+$' AND btrim(credit->>'name') <> ''
              ORDER BY person_id)
    ) AS answers FROM archive a
)
SELECT old.id, ci.external_identity_id IS NOT NULL, old.answers::text,
       jsonb_build_array(ci.store_date, ci.volume_comicvine_id, ci.cover_image_url,
           ARRAY(SELECT DISTINCT edge.comicvine_id
                 FROM public.comicvine_issue_entities edge
                 WHERE edge.issue_external_identity_id = old.id AND edge.kind = 'person'
                 ORDER BY edge.comicvine_id))::text
FROM old LEFT JOIN public.comicvine_issues ci ON ci.external_identity_id = old.id
ORDER BY old.id
