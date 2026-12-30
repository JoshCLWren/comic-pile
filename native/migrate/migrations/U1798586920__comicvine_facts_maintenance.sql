-- Keep shared comic facts current with the ComicVine feed (#8268, part of
-- #7575). Design: docs/COMIC_FACTS_DESIGN.md.
--
-- Scope: ongoing maintenance only. No backfill of existing rows (the owner
-- runs the one-off fill separately); facts appear for an identity when its
-- feed rows are next written or its catalog link is next written.
--
-- Every ComicVine feed write funnels through `external_identities`: the
-- `comicvine_normalize` trigger rebuilds the typed `comicvine_*` rows in the
-- writer's transaction. The triggers below run in that same transaction, so
-- shared facts follow the committed feed state and a rolled-back or failed
-- refresh changes nothing here.
--
-- Failure rule: `comicvine_normalize` deletes the typed rows first and then
-- reports failure (unusable external id, or a ComicVine id already owned by
-- another identity) by leaving no `comicvine_issues` row. That is a failed
-- ingestion, not evidence an assertion disappeared, so the sync below leaves
-- existing ComicVine support untouched in that case. A later successful
-- retry resyncs from the typed rows.
--
-- Entities are identified by provider identity (`entity_source_ids`), never
-- by display name: two ComicVine characters sharing a name stay two
-- entities. A person credit with no role cannot become a fact (the facts
-- schema requires a role for credits) and is skipped.
--
-- `source_record_ref` is the stable provider record key
-- `comicvine:issue:<comicvine id>`, so an admin correction targeting it
-- still suppresses the assertion when the same record is dropped and later
-- reasserted. Admin rows are never touched by this sync; a fact is deleted
-- only when no `fact_sources` row of any kind remains, so durable hides and
-- corrections survive source removal and reassertion.

CREATE VIEW public.comicvine_desired_issue_facts AS
SELECT
    cie.issue_external_identity_id AS identity_id,
    ci.id AS subject_catalog_issue_id,
    cie.kind AS comicvine_kind,
    cie.comicvine_id,
    ce.name AS display_name,
    CASE cie.kind
        WHEN 'person' THEN 'credit'::public.fact_kind
        ELSE cie.kind::text::public.fact_kind
    END AS fact_kind,
    cie.role,
    'comicvine:issue:' || cvi.comicvine_id::text AS source_record_ref
FROM public.comicvine_issue_entities cie
JOIN public.comicvine_entities ce
  ON ce.kind = cie.kind AND ce.comicvine_id = cie.comicvine_id
JOIN public.catalog_issues ci
  ON ci.canonical_external_identity_id = cie.issue_external_identity_id
JOIN public.comicvine_issues cvi
  ON cvi.external_identity_id = cie.issue_external_identity_id
WHERE cie.kind <> 'person' OR cie.role IS NOT NULL;

CREATE FUNCTION public.comicvine_facts_sync(
    p_identity_id integer,
    force_remove boolean DEFAULT false
)
RETURNS void
LANGUAGE plpgsql
AS $$
DECLARE
    identity record;
    removing boolean;
BEGIN
    -- Serialize syncs of one identity (feed refresh vs catalog relink) on
    -- the identity row itself. A per-identity advisory lock would pile up
    -- in the lock table when one transaction syncs many identities (bulk
    -- catalog commits); a tuple lock does not.
    SELECT provider, entity_type, external_id
    INTO identity
    FROM public.external_identities
    WHERE id = p_identity_id
    FOR UPDATE;

    removing := force_remove
        OR NOT FOUND
        OR identity.provider <> 'comicvine'
        OR identity.entity_type <> 'issue';

    IF NOT removing THEN
        -- Failed ingestion: normalize left no typed issue row. Keep the
        -- existing support; only a successful refresh may drop assertions.
        IF identity.external_id !~ '^\s*(\d+-)?\d{1,18}\s*$'
           OR NOT EXISTS (
               SELECT 1 FROM public.comicvine_issues
               WHERE external_identity_id = p_identity_id
           ) THEN
            RETURN;
        END IF;
    END IF;

    -- Lock facts this identity currently supports, in id order, so a
    -- concurrent admin correction or other-source assertion cannot be
    -- cascade-deleted by the orphan cleanup below: it waits, then fails
    -- visibly on the foreign key if the fact went away.
    PERFORM 1
    FROM public.facts f
    JOIN public.fact_sources fs ON fs.fact_id = f.id
    WHERE fs.source_kind = 'comicvine'
      AND fs.comicvine_issue_external_identity_id = p_identity_id
    ORDER BY f.id
    FOR UPDATE OF f;

    IF removing THEN
        WITH stale AS (
            DELETE FROM public.fact_sources fs
            WHERE fs.source_kind = 'comicvine'
              AND fs.comicvine_issue_external_identity_id = p_identity_id
              AND NOT fs.is_correction
            RETURNING fs.id, fs.fact_id
        )
        DELETE FROM public.facts f
        WHERE f.id IN (SELECT fact_id FROM stale)
          AND NOT EXISTS (
              SELECT 1 FROM public.fact_sources fs2
              WHERE fs2.fact_id = f.id
                AND fs2.id NOT IN (SELECT id FROM stale)
          );
        RETURN;
    END IF;

    -- Serialize entity creation across identities so concurrent refreshes
    -- cannot create two entities for one ComicVine
    -- person/character/team/arc/location. One lock, taken only when a
    -- desired provider identity has no entity yet: a lock per entity
    -- exhausts shared memory when one transaction seeds many credits.
    -- The insert below rechecks after the lock, so a waiter sees the
    -- winner's committed link and creates nothing.
    IF EXISTS (
        SELECT 1
        FROM public.comicvine_desired_issue_facts d
        WHERE d.identity_id = comicvine_facts_sync.p_identity_id
          AND NOT EXISTS (
              SELECT 1 FROM public.entity_source_ids esi
              WHERE esi.source_kind = 'comicvine'
                AND esi.comicvine_entity_kind = d.comicvine_kind
                AND esi.comicvine_entity_id = d.comicvine_id
          )
    ) THEN
        PERFORM pg_advisory_xact_lock(
            hashtext('comicvine-facts-entity-creation'));
    END IF;

    -- Create entities for provider identities not seen before and link
    -- them. Same-name entities are matched by row number within the
    -- (kind, normalized name) group, never merged by name.
    WITH desired_entities AS (
        SELECT DISTINCT comicvine_kind, comicvine_id, display_name
        FROM public.comicvine_desired_issue_facts
        WHERE identity_id = comicvine_facts_sync.p_identity_id
    ),
    missing AS (
        SELECT d.*,
               row_number() OVER (
                   PARTITION BY d.comicvine_kind,
                                lower(btrim(d.display_name))
                   ORDER BY d.comicvine_id
               ) AS rn
        FROM desired_entities d
        WHERE NOT EXISTS (
            SELECT 1 FROM public.entity_source_ids esi
            WHERE esi.source_kind = 'comicvine'
              AND esi.comicvine_entity_kind = d.comicvine_kind
              AND esi.comicvine_entity_id = d.comicvine_id
        )
    ),
    inserted AS (
        INSERT INTO public.entities (kind, display_name, normalized_name)
        SELECT comicvine_kind::text::public.entity_kind,
               btrim(display_name),
               lower(btrim(display_name))
        FROM missing
        RETURNING id, kind, normalized_name
    ),
    numbered_inserted AS (
        SELECT id, kind, normalized_name,
               row_number() OVER (
                   PARTITION BY kind, normalized_name ORDER BY id
               ) AS rn
        FROM inserted
    )
    INSERT INTO public.entity_source_ids (
        entity_id, source_kind, comicvine_entity_kind, comicvine_entity_id,
        source_record_id, last_seen_at
    )
    SELECT ni.id, 'comicvine', m.comicvine_kind, m.comicvine_id,
           m.comicvine_id::text, now()
    FROM missing m
    JOIN numbered_inserted ni
      ON ni.kind::text = m.comicvine_kind::text
     AND ni.normalized_name = lower(btrim(m.display_name))
     AND ni.rn = m.rn
    ON CONFLICT DO NOTHING;

    -- Refresh last-seen, and the display name while ComicVine is the
    -- entity's only, non-manual source link.
    UPDATE public.entity_source_ids esi
    SET last_seen_at = now(),
        source_record_id = d.comicvine_id::text
    FROM (
        SELECT DISTINCT comicvine_kind, comicvine_id
        FROM public.comicvine_desired_issue_facts
        WHERE identity_id = comicvine_facts_sync.p_identity_id
    ) d
    WHERE esi.source_kind = 'comicvine'
      AND esi.comicvine_entity_kind = d.comicvine_kind
      AND esi.comicvine_entity_id = d.comicvine_id;

    UPDATE public.entities e
    SET display_name = btrim(d.display_name),
        normalized_name = lower(btrim(d.display_name)),
        updated_at = now()
    FROM (
        SELECT DISTINCT comicvine_kind, comicvine_id, display_name
        FROM public.comicvine_desired_issue_facts
        WHERE identity_id = comicvine_facts_sync.p_identity_id
    ) d
    JOIN public.entity_source_ids esi
      ON esi.source_kind = 'comicvine'
     AND esi.comicvine_entity_kind = d.comicvine_kind
     AND esi.comicvine_entity_id = d.comicvine_id
     AND esi.created_by_user_id IS NULL
    WHERE e.id = esi.entity_id
      AND NOT EXISTS (
          SELECT 1 FROM public.entity_source_ids other
          WHERE other.entity_id = e.id AND other.id <> esi.id
      )
      AND (e.display_name IS DISTINCT FROM btrim(d.display_name)
           OR e.normalized_name IS DISTINCT FROM lower(btrim(d.display_name)));

    INSERT INTO public.facts (
        subject_catalog_issue_id, entity_id, role, fact_kind
    )
    SELECT DISTINCT
        d.subject_catalog_issue_id, esi.entity_id, d.role, d.fact_kind
    FROM public.comicvine_desired_issue_facts d
    JOIN public.entity_source_ids esi
      ON esi.source_kind = 'comicvine'
     AND esi.comicvine_entity_kind = d.comicvine_kind
     AND esi.comicvine_entity_id = d.comicvine_id
    WHERE d.identity_id = comicvine_facts_sync.p_identity_id
    ON CONFLICT DO NOTHING;

    INSERT INTO public.fact_sources (
        fact_id, source_kind, comicvine_issue_external_identity_id,
        source_record_ref, last_seen_at
    )
    SELECT DISTINCT ON (f.id)
        f.id, 'comicvine', comicvine_facts_sync.p_identity_id,
        d.source_record_ref, now()
    FROM public.comicvine_desired_issue_facts d
    JOIN public.entity_source_ids esi
      ON esi.source_kind = 'comicvine'
     AND esi.comicvine_entity_kind = d.comicvine_kind
     AND esi.comicvine_entity_id = d.comicvine_id
    JOIN public.facts f
      ON f.subject_catalog_issue_id = d.subject_catalog_issue_id
     AND f.entity_id = esi.entity_id
     AND f.fact_kind = d.fact_kind
     AND COALESCE(f.role, '') = COALESCE(d.role, '')
    WHERE d.identity_id = comicvine_facts_sync.p_identity_id
    ORDER BY f.id
    ON CONFLICT (fact_id, source_kind, comicvine_issue_external_identity_id)
        WHERE comicvine_issue_external_identity_id IS NOT NULL
    DO UPDATE SET last_seen_at = EXCLUDED.last_seen_at,
                  source_record_ref = EXCLUDED.source_record_ref;

    -- Drop only this identity's stale support. Other sources and admin
    -- rows stay; a fact left with no source row at all is deleted with it.
    WITH stale AS (
        DELETE FROM public.fact_sources fs
        WHERE fs.source_kind = 'comicvine'
          AND fs.comicvine_issue_external_identity_id = p_identity_id
          AND NOT fs.is_correction
          AND NOT EXISTS (
              SELECT 1
              FROM public.comicvine_desired_issue_facts d
              JOIN public.entity_source_ids esi
                ON esi.source_kind = 'comicvine'
               AND esi.comicvine_entity_kind = d.comicvine_kind
               AND esi.comicvine_entity_id = d.comicvine_id
              JOIN public.facts f
                ON f.subject_catalog_issue_id = d.subject_catalog_issue_id
               AND f.entity_id = esi.entity_id
               AND f.fact_kind = d.fact_kind
               AND COALESCE(f.role, '') = COALESCE(d.role, '')
              WHERE d.identity_id = comicvine_facts_sync.p_identity_id
                AND f.id = fs.fact_id
          )
        RETURNING fs.id, fs.fact_id
    )
    DELETE FROM public.facts f
    WHERE f.id IN (SELECT fact_id FROM stale)
      AND NOT EXISTS (
          SELECT 1 FROM public.fact_sources fs2
          WHERE fs2.fact_id = f.id
            AND fs2.id NOT IN (SELECT id FROM stale)
      );
END;
$$;

CREATE FUNCTION public.comicvine_facts_identity_trigger()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.provider = 'comicvine'
       OR (TG_OP = 'UPDATE' AND OLD.provider = 'comicvine') THEN
        PERFORM public.comicvine_facts_sync(NEW.id);
    END IF;
    RETURN NULL;
END;
$$;

-- Name sorts after trg_external_identities_comicvine_normalize, so same-
-- timing triggers fire normalize first and this sync sees the typed rows
-- the writer's transaction just produced.
CREATE TRIGGER trg_external_identities_comicvine_normalize_facts
    AFTER INSERT OR UPDATE OF metadata_json, external_id, entity_type, provider
    ON public.external_identities
    FOR EACH ROW
    EXECUTE FUNCTION public.comicvine_facts_identity_trigger();

CREATE FUNCTION public.comicvine_facts_catalog_trigger()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    -- Sync in identity-id order so two relinks cannot deadlock on the
    -- identity row locks.
    IF TG_OP = 'UPDATE'
       AND OLD.canonical_external_identity_id
           IS DISTINCT FROM NEW.canonical_external_identity_id THEN
        IF OLD.canonical_external_identity_id
               < NEW.canonical_external_identity_id THEN
            PERFORM public.comicvine_facts_sync(
                OLD.canonical_external_identity_id);
            PERFORM public.comicvine_facts_sync(
                NEW.canonical_external_identity_id);
        ELSE
            PERFORM public.comicvine_facts_sync(
                NEW.canonical_external_identity_id);
            PERFORM public.comicvine_facts_sync(
                OLD.canonical_external_identity_id);
        END IF;
    ELSE
        PERFORM public.comicvine_facts_sync(
            NEW.canonical_external_identity_id);
    END IF;
    RETURN NULL;
END;
$$;

CREATE TRIGGER trg_catalog_issues_comicvine_facts
    AFTER INSERT OR UPDATE OF canonical_external_identity_id
    ON public.catalog_issues
    FOR EACH ROW
    EXECUTE FUNCTION public.comicvine_facts_catalog_trigger();

CREATE FUNCTION public.comicvine_facts_identity_delete_trigger()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF OLD.provider = 'comicvine' THEN
        -- Remove this identity's support (and facts left with no source
        -- row) instead of letting the FK cascade orphan the facts. Admin
        -- rows keep their fact.
        PERFORM public.comicvine_facts_sync(OLD.id, true);
    END IF;
    RETURN OLD;
END;
$$;

CREATE TRIGGER trg_external_identities_comicvine_facts_delete
    BEFORE DELETE ON public.external_identities
    FOR EACH ROW
    EXECUTE FUNCTION public.comicvine_facts_identity_delete_trigger();
