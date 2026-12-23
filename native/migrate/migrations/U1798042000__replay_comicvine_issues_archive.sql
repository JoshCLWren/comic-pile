-- #7578 (part of #7575): replay the existing archive rows into the typed
-- comicvine_issues row so the #7578 readers (the #7578 snapshot CTEs and the
-- core transaction loader) see one typed source of truth without a second
-- backfill write path.
--
-- The typed rows are already filled by `U1797860157__comicvine_normalize_and_
-- backfill` and by the write trigger on every import; this migration is
-- idempotent and covers an identity whose typed row is missing (for example a
-- database restored before that backfill ran). It fills one typed row per
-- archive issue and leaves every other typed column, and `metadata_json`
-- itself, untouched. Nothing is dropped or overwritten: a typed value that
-- differs from the archive is never rewritten here, so an earlier fix is not
-- lost.
--
-- Mapping rules are the same literal precedence the normalize function uses:
-- ComicVine id from the archive `id`, volume `volume_id`, else `volume.id`,
-- else the raw provider payload's `volume.id`; issue number from
-- `issue_number`, else the raw payload. Both sides are looked up through the
-- same single archive scan, so the inserts stay in step.

WITH archive AS (
    SELECT a.id AS external_identity_id,
           public.comicvine_safe_int(a.metadata_json #>> '{id}') AS comicvine_id,
           public.comicvine_safe_int(
               CASE
                   WHEN btrim(a.metadata_json ->> 'volume_id') <> ''
                       THEN a.metadata_json ->> 'volume_id'
                   WHEN btrim((a.metadata_json #> '{volume,id}')::text) <> ''
                       THEN (a.metadata_json #> '{volume,id}')::text
                   ELSE (a.metadata_json #> '{raw_provider_payload,volume,id}')::text
               END
           ) AS volume_comicvine_id,
           CASE
               WHEN NULLIF(btrim(a.metadata_json ->> 'issue_number'), '') IS NOT NULL
                   THEN btrim(a.metadata_json ->> 'issue_number')
               ELSE (a.metadata_json #> '{raw_provider_payload,issue_number}')::text
           END AS issue_number
    FROM external_identities a
    WHERE a.provider = 'comicvine'
      AND a.entity_type = 'issue'
      AND NOT EXISTS (
          SELECT 1 FROM public.comicvine_issues ci
           WHERE ci.external_identity_id = a.id
      )
)
INSERT INTO public.comicvine_issues (
    external_identity_id, comicvine_id, volume_comicvine_id, issue_number
)
SELECT external_identity_id, comicvine_id, volume_comicvine_id, issue_number
FROM archive
WHERE comicvine_id IS NOT NULL
ON CONFLICT (comicvine_id) DO NOTHING;
