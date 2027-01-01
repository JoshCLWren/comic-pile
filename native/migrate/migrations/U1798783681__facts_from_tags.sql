-- #8271: admin-reviewed copy of tag-only character/team/story-arc facts into
-- shared facts (part of #7575). Design: docs/COMIC_FACTS_DESIGN.md.
--
-- Additive only. Applying this migration creates the review report, its
-- candidate rows, a read-only candidate view and two guarded functions. It
-- does NOT copy any data on apply, does NOT write, delete or alter any tag
-- row or tag assignment, does NOT merge entities, and does NOT manufacture
-- a source record key.
--
-- Owner clarification on #8271 (2026-12-29) takes precedence over the file
-- suggestion: this data move is admin (Claude) work, not an automatic
-- production migration. The manual run is:
--   1. SELECT public.facts_from_tags_review();
--      Lists every character:/team:/arc: tag assignment with its skip reason
--      and, for an ambiguous name, the candidate entity rows.
--   2. For each row to copy, the admin records an established GCD record key
--      and re-runs the review:
--        UPDATE public.fact_tag_copy_reviews
--           SET gcd_source_ref = '<established GCD record key>'
--         WHERE id = <review_id>;
--        SELECT public.facts_from_tags_review();
--      Without that annotation the row stays 'missing_gcd_provenance' and
--      the copy function refuses. An annotation never forces readiness: the
--      reason is re-derived from the live state.
--   3. Only for a row confirmed as a single unambiguous same-kind entity and
--      now 'ready', call in a guarded transaction:
--        SELECT public.facts_from_tags_copy_reviewed(
--            <review_id>, <admin_user_id>, '<same established GCD key>');
-- Private tags, ambiguous names, missing entities, missing provenance and
-- unmapped subjects stay on the report unchanged. Tags and tag assignments
-- are never written, deleted or altered by this mechanism.

CREATE TABLE public.fact_tag_copy_reviews (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    tag_id integer NOT NULL
        REFERENCES public.tags (id) ON DELETE CASCADE,
    tag_assignment_id integer NOT NULL
        REFERENCES public.tag_assignments_arc (id) ON DELETE CASCADE,
    subject_catalog_issue_id bigint NULL
        REFERENCES public.catalog_issues (id) ON DELETE CASCADE,
    subject_catalog_series_id bigint NULL
        REFERENCES public.catalog_series (id) ON DELETE CASCADE,
    entity_kind public.entity_kind NOT NULL,
    tag_name text NOT NULL,
    normalized_entity_name text NOT NULL,
    reason text NOT NULL,
    unique_entity_id bigint NULL
        REFERENCES public.entities (id) ON DELETE SET NULL,
    -- The admin-established GCD record key for this row. NULL until the
    -- admin annotates it; never derived or manufactured by this mechanism.
    gcd_source_ref text NULL,
    reviewed_by_user_id integer NULL
        REFERENCES public.users (id) ON DELETE SET NULL,
    reviewed_at timestamptz NULL,
    copied_fact_id bigint NULL
        REFERENCES public.facts (id) ON DELETE SET NULL,
    copied_at timestamptz NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT fact_tag_copy_reviews_subject_arc
        CHECK (num_nonnulls(subject_catalog_issue_id, subject_catalog_series_id) <= 1),
    CONSTRAINT fact_tag_copy_reviews_normalized_name
        CHECK (normalized_entity_name = lower(btrim(normalized_entity_name))),
    CONSTRAINT fact_tag_copy_reviews_reason_known
        CHECK (reason IN (
            'private_tag', 'empty_name', 'no_catalog_subject',
            'no_entity_match', 'ambiguous_name', 'already_in_facts',
            'missing_gcd_provenance', 'ready', 'copied'
        )),
    -- The unique-entity completeness of a review is re-derived live by
    -- facts_from_tags_review() and enforced by facts_from_tags_copy_reviewed();
    -- the static shape only pairs the review timestamp with a non-blank GCD
    -- ref, so an admin annotation survives a temporary loss of the entity
    -- match instead of being deleted. The reviewer id is deliberately not
    -- required alongside reviewed_at: reviewed_by_user_id is ON DELETE SET
    -- NULL, so deleting the reviewer must null the id and keep the timestamp
    -- and GCD ref as the audit record, not fail the delete.
    -- facts_from_tags_copy_reviewed() still sets reviewer, timestamp and ref
    -- together; a NULL reviewer with a timestamp is only the post-deletion
    -- state.
    CONSTRAINT fact_tag_copy_reviews_review_shape
        CHECK (
            (reviewed_by_user_id IS NULL AND reviewed_at IS NULL)
            OR (reviewed_at IS NOT NULL
                AND gcd_source_ref IS NOT NULL AND btrim(gcd_source_ref) <> '')
        ),
    -- A completed copy record pairs its timestamp with a non-blank GCD ref;
    -- whether the row is currently copyable is the derived reason's job, so
    -- the record also survives a temporary loss of the entity match. Neither
    -- the copied fact nor the reviewer is required alongside copied_at: both
    -- are ON DELETE SET NULL, so deleting the copied fact or the reviewer
    -- after a copy must null that id and keep copied_at (and the GCD ref)
    -- as the audit record, not fail the delete.
    CONSTRAINT fact_tag_copy_reviews_copy_shape
        CHECK (
            (copied_fact_id IS NULL AND copied_at IS NULL)
            OR (copied_at IS NOT NULL
                AND gcd_source_ref IS NOT NULL AND btrim(gcd_source_ref) <> '')
        )
);

-- Candidate entities for an ambiguous name live in real FK rows, never an
-- id array or JSON list (DATABASE_DEFAULTS_ADR.md R1/R2).
CREATE TABLE public.fact_tag_copy_review_candidates (
    review_id bigint NOT NULL
        REFERENCES public.fact_tag_copy_reviews (id) ON DELETE CASCADE,
    entity_id bigint NOT NULL
        REFERENCES public.entities (id) ON DELETE CASCADE,
    PRIMARY KEY (review_id, entity_id)
);

CREATE UNIQUE INDEX ux_fact_tag_copy_reviews_assignment
    ON public.fact_tag_copy_reviews (tag_id, tag_assignment_id);
CREATE INDEX ix_fact_tag_copy_reviews_tag_assignment_id
    ON public.fact_tag_copy_reviews (tag_assignment_id);
CREATE INDEX ix_fact_tag_copy_reviews_subject_catalog_issue_id
    ON public.fact_tag_copy_reviews (subject_catalog_issue_id);
CREATE INDEX ix_fact_tag_copy_reviews_subject_catalog_series_id
    ON public.fact_tag_copy_reviews (subject_catalog_series_id);
CREATE INDEX ix_fact_tag_copy_reviews_unique_entity_id
    ON public.fact_tag_copy_reviews (unique_entity_id);
CREATE INDEX ix_fact_tag_copy_reviews_reviewed_by_user_id
    ON public.fact_tag_copy_reviews (reviewed_by_user_id);
CREATE INDEX ix_fact_tag_copy_reviews_copied_fact_id
    ON public.fact_tag_copy_reviews (copied_fact_id);
CREATE INDEX ix_fact_tag_copy_reviews_reason
    ON public.fact_tag_copy_reviews (reason, entity_kind);
CREATE INDEX ix_fact_tag_copy_review_candidates_entity_id
    ON public.fact_tag_copy_review_candidates (entity_id);

-- Retention (DATABASE_DEFAULTS_ADR.md R5): the report is bounded by live tag
-- assignments. facts_from_tags_review() deletes every row whose tag or
-- assignment no longer exists, and each row cascades with its tag and
-- assignment. After an admin-reviewed copy run the admin deletes the resolved
-- ('copied') and resolved-away rows; there is no time expiry.
COMMENT ON TABLE public.fact_tag_copy_reviews
    IS 'Admin-reviewed working set (#8271); refreshed by facts_from_tags_review(), pruned with its tag/assignment, admin deletes resolved rows after audit.';

-- Read-only derivation of the character:/team:/arc: tag assignments that
-- could carry catalog metadata, with their resolved catalog subject. A
-- reading-list assignment resolves to no catalog subject and is reported
-- 'no_catalog_subject' instead of being hidden.
CREATE VIEW public.facts_from_tags_candidates AS
SELECT
    ta.id AS tag_assignment_id,
    t.id AS tag_id,
    t.name AS tag_name,
    t.scope,
    t.owner_user_id,
    (CASE
        WHEN lower(t.name) LIKE 'character:%' THEN 'character'
        WHEN lower(t.name) LIKE 'team:%' THEN 'team'
        WHEN lower(t.name) LIKE 'arc:%' THEN 'story_arc'
     END)::public.entity_kind AS entity_kind,
    btrim(substr(
        t.name,
        CASE
            WHEN lower(t.name) LIKE 'character:%' THEN 11
            WHEN lower(t.name) LIKE 'team:%' THEN 6
            ELSE 5
        END
    )) AS entity_name,
    i.catalog_issue_id,
    th.catalog_series_id
FROM public.tag_assignments_arc ta
JOIN public.tags t ON t.id = ta.tag_id
LEFT JOIN public.issues i ON i.id = ta.issue_id
LEFT JOIN public.threads th ON th.id = ta.thread_id
WHERE lower(t.name) LIKE 'character:%'
   OR lower(t.name) LIKE 'team:%'
   OR lower(t.name) LIKE 'arc:%';

-- Refresh the listed review report from current tags/assignments/entities.
-- Set-based and idempotent; never writes a tag, assignment or entity row.
-- Admin-supplied provenance, review and copy fields survive a refresh while
-- the tag name, kind and subject are unchanged, even when the exactly-one
-- entity match is temporarily lost; they are cleared only when the tag name,
-- kind or subject actually changes.
CREATE FUNCTION public.facts_from_tags_review()
RETURNS void
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $$
BEGIN
    -- Serialize sibling review refreshes and copy_reviewed() transactions.
    -- A transactional advisory lock is held until the calling transaction
    -- commits, so a copy that calls review() cannot have its freshly written
    -- review/copy fields overwritten by a concurrent refresh running on an
    -- older snapshot. Always take this lock before any table or row locks
    -- so sibling writers cannot deadlock.
    PERFORM pg_advisory_xact_lock(
        hashtext('facts-from-tags-review'));

    DELETE FROM public.fact_tag_copy_reviews r
    WHERE NOT EXISTS (
        SELECT 1 FROM public.facts_from_tags_candidates c
        WHERE c.tag_id = r.tag_id
          AND c.tag_assignment_id = r.tag_assignment_id
    );

    WITH derived AS (
        SELECT c.*,
               lower(btrim(c.entity_name)) AS normalized_entity_name,
               (c.scope = 'global' AND c.owner_user_id IS NULL) AS is_global
        FROM public.facts_from_tags_candidates c
    ),
    entity_matches AS (
        SELECT d.tag_assignment_id,
               count(e.id) AS match_count,
               min(e.id) AS unique_entity_id
        FROM derived d
        JOIN public.entities e
          ON e.kind = d.entity_kind
         AND e.normalized_name = lower(btrim(d.entity_name))
        GROUP BY d.tag_assignment_id
    ),
    reasoned AS (
        SELECT
            d.tag_id,
            d.tag_assignment_id,
            d.entity_kind,
            d.tag_name,
            d.normalized_entity_name,
            d.catalog_issue_id,
            d.catalog_series_id,
            CASE WHEN coalesce(m.match_count, 0) = 1
                 THEN m.unique_entity_id END AS unique_entity_id,
            r.gcd_source_ref,
            r.reviewed_by_user_id,
            r.reviewed_at,
            r.copied_fact_id,
            r.copied_at,
            -- True when a stored review row keeps its identity (name, kind
            -- and subject); its admin fields are then preserved whatever the
            -- freshly derived reason says.
            (r.tag_name IS NOT DISTINCT FROM d.tag_name
             AND r.entity_kind IS NOT DISTINCT FROM d.entity_kind
             AND r.subject_catalog_issue_id IS NOT DISTINCT FROM d.catalog_issue_id
             AND r.subject_catalog_series_id IS NOT DISTINCT FROM d.catalog_series_id
            ) AS keep_admin_fields,
            CASE
                WHEN NOT d.is_global THEN 'private_tag'
                WHEN btrim(d.entity_name) = '' THEN 'empty_name'
                WHEN d.catalog_issue_id IS NULL AND d.catalog_series_id IS NULL
                    THEN 'no_catalog_subject'
                WHEN coalesce(m.match_count, 0) = 0 THEN 'no_entity_match'
                WHEN m.match_count > 1 THEN 'ambiguous_name'
                WHEN r.copied_fact_id IS NOT NULL
                     AND r.reviewed_by_user_id IS NOT NULL
                     AND r.gcd_source_ref IS NOT NULL
                     AND btrim(r.gcd_source_ref) <> ''
                     AND EXISTS (
                         SELECT 1 FROM public.fact_sources fs
                         WHERE fs.fact_id = r.copied_fact_id
                           AND fs.source_kind = 'gcd'
                           AND fs.gcd_source_ref = r.gcd_source_ref
                     )
                    THEN 'copied'
                WHEN EXISTS (
                    SELECT 1 FROM public.facts f
                    WHERE f.fact_kind = d.entity_kind::text::public.fact_kind
                      AND f.entity_id = m.unique_entity_id
                      AND (
                          (d.catalog_issue_id IS NOT NULL
                           AND f.subject_catalog_issue_id = d.catalog_issue_id)
                          OR (d.catalog_series_id IS NOT NULL
                              AND f.subject_catalog_series_id = d.catalog_series_id)
                      )
                ) THEN 'already_in_facts'
                WHEN r.gcd_source_ref IS NULL OR btrim(r.gcd_source_ref) = ''
                    THEN 'missing_gcd_provenance'
                ELSE 'ready'
            END AS reason
        FROM derived d
        LEFT JOIN entity_matches m ON m.tag_assignment_id = d.tag_assignment_id
        LEFT JOIN public.fact_tag_copy_reviews r
          ON r.tag_id = d.tag_id
         AND r.tag_assignment_id = d.tag_assignment_id
    )
    INSERT INTO public.fact_tag_copy_reviews (
        tag_id, tag_assignment_id, subject_catalog_issue_id,
        subject_catalog_series_id, entity_kind, tag_name,
        normalized_entity_name, reason, unique_entity_id,
        gcd_source_ref, reviewed_by_user_id, reviewed_at,
        copied_fact_id, copied_at
    )
    SELECT
        tag_id, tag_assignment_id, catalog_issue_id, catalog_series_id,
        entity_kind, tag_name, normalized_entity_name, reason, unique_entity_id,
        -- keep_admin_fields already carries the stored admin fields while
        -- the tag name, kind and subject are unchanged, whatever the fresh
        -- reason is; a changed identity proposes NULL and clears them.
        CASE WHEN keep_admin_fields THEN gcd_source_ref END,
        CASE WHEN keep_admin_fields THEN reviewed_by_user_id END,
        CASE WHEN keep_admin_fields THEN reviewed_at END,
        CASE WHEN keep_admin_fields THEN copied_fact_id END,
        CASE WHEN keep_admin_fields THEN copied_at END
    FROM reasoned
    ON CONFLICT (tag_id, tag_assignment_id) DO UPDATE SET
        subject_catalog_issue_id = EXCLUDED.subject_catalog_issue_id,
        subject_catalog_series_id = EXCLUDED.subject_catalog_series_id,
        entity_kind = EXCLUDED.entity_kind,
        tag_name = EXCLUDED.tag_name,
        normalized_entity_name = EXCLUDED.normalized_entity_name,
        reason = EXCLUDED.reason,
        unique_entity_id = EXCLUDED.unique_entity_id,
        gcd_source_ref = EXCLUDED.gcd_source_ref,
        reviewed_by_user_id = EXCLUDED.reviewed_by_user_id,
        reviewed_at = EXCLUDED.reviewed_at,
        copied_fact_id = EXCLUDED.copied_fact_id,
        copied_at = EXCLUDED.copied_at,
        updated_at = now();

    DELETE FROM public.fact_tag_copy_review_candidates c
    USING public.fact_tag_copy_reviews r
    WHERE c.review_id = r.id
      AND (r.reason <> 'ambiguous_name'
           OR NOT EXISTS (
               SELECT 1 FROM public.entities e
               WHERE e.id = c.entity_id
                 AND e.kind = r.entity_kind
                 AND e.normalized_name = r.normalized_entity_name
           ));

    INSERT INTO public.fact_tag_copy_review_candidates (review_id, entity_id)
    SELECT r.id, e.id
    FROM public.fact_tag_copy_reviews r
    JOIN public.entities e
      ON e.kind = r.entity_kind
     AND e.normalized_name = r.normalized_entity_name
    WHERE r.reason = 'ambiguous_name'
    ON CONFLICT DO NOTHING;
END;
$$;

-- Copy one admin-reviewed, unambiguous same-kind tag fact with an established
-- GCD source record key. Refuses private tags, ambiguous/missing entities,
-- stale reviews, blank provenance, a non-admin reviewer, and a ref that
-- differs from the one already recorded on the review row. Idempotent on
-- replay; never writes a tag, a tag assignment, or a new entity, and never
-- merges two entities.
CREATE FUNCTION public.facts_from_tags_copy_reviewed(
    p_review_id bigint,
    p_admin_user_id integer,
    p_gcd_source_ref text
)
RETURNS bigint
LANGUAGE plpgsql
SET search_path = pg_catalog, public
AS $$
DECLARE
    review public.fact_tag_copy_reviews%ROWTYPE;
    tagged record;
    v_match_count bigint;
    v_entity_id bigint;
    v_fact_id bigint;
    v_ref text;
BEGIN
    v_ref := btrim(coalesce(p_gcd_source_ref, ''));
    IF v_ref = '' THEN
        RAISE EXCEPTION 'an established GCD source record ref is required';
    END IF;

    IF NOT EXISTS (
        SELECT 1 FROM public.users u
        WHERE u.id = p_admin_user_id AND u.is_admin
    ) THEN
        RAISE EXCEPTION 'reviewed tag copy requires an admin reviewer';
    END IF;

    -- Refresh in the same transaction so a stale review cannot outlive a
    -- changed tag, subject or entity set.
    PERFORM public.facts_from_tags_review();

    SELECT * INTO review
    FROM public.fact_tag_copy_reviews
    WHERE id = p_review_id
    FOR UPDATE;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'tag copy review % does not exist', p_review_id;
    END IF;
    IF review.reason NOT IN ('ready', 'copied') THEN
        RAISE EXCEPTION 'tag copy review % is not copyable (reason: %)',
            p_review_id, review.reason;
    END IF;

    -- Never overwrite an already-recorded provenance ref with a different
    -- one: a changed ref is an unverified assertion, not a correction.
    IF review.gcd_source_ref IS NOT NULL
       AND btrim(review.gcd_source_ref) <> ''
       AND btrim(review.gcd_source_ref) <> v_ref THEN
        RAISE EXCEPTION
            'tag copy review % already records GCD source ref %, refusing %',
            p_review_id, btrim(review.gcd_source_ref), v_ref;
    END IF;

    SELECT t.scope, t.owner_user_id, t.name,
           i.catalog_issue_id, th.catalog_series_id
    INTO tagged
    FROM public.tag_assignments_arc ta
    JOIN public.tags t ON t.id = ta.tag_id
    LEFT JOIN public.issues i ON i.id = ta.issue_id
    LEFT JOIN public.threads th ON th.id = ta.thread_id
    WHERE ta.id = review.tag_assignment_id
      AND t.id = review.tag_id
    FOR UPDATE OF t, ta;

    IF NOT FOUND
       OR tagged.scope <> 'global'
       OR tagged.owner_user_id IS NOT NULL THEN
        RAISE EXCEPTION 'private tag % cannot become shared catalog metadata',
            review.tag_id;
    END IF;
    -- The live tag name must still match the reviewed one (trimmed on both
    -- sides so a trailing-whitespace tag cannot pass review() and then be
    -- permanently rejected here, or vice versa), and the subject arc must
    -- still resolve to exactly one catalog subject.
    IF tagged.catalog_issue_id IS DISTINCT FROM review.subject_catalog_issue_id
       OR tagged.catalog_series_id IS DISTINCT FROM review.subject_catalog_series_id
       OR lower(btrim(tagged.name)) IS DISTINCT FROM lower(btrim(review.tag_name))
       OR num_nonnulls(tagged.catalog_issue_id, tagged.catalog_series_id) <> 1 THEN
        RAISE EXCEPTION 'tag copy review % subject or tag changed', p_review_id;
    END IF;

    SELECT count(*), min(e.id)
    INTO v_match_count, v_entity_id
    FROM public.entities e
    WHERE e.kind = review.entity_kind
      AND e.normalized_name = review.normalized_entity_name;

    -- Exactly one existing entity of the same kind, equal to the reviewed
    -- match. Never merge by name alone and never create an entity from a
    -- tag name without an admin link decision.
    IF v_match_count <> 1 OR v_entity_id IS DISTINCT FROM review.unique_entity_id THEN
        RAISE EXCEPTION 'ambiguous or missing % entity for % (% candidates)',
            review.entity_kind, review.normalized_entity_name, v_match_count;
    END IF;

    INSERT INTO public.facts (
        subject_catalog_issue_id, subject_catalog_series_id, entity_id, fact_kind
    )
    VALUES (
        review.subject_catalog_issue_id, review.subject_catalog_series_id,
        v_entity_id, review.entity_kind::text::public.fact_kind
    )
    ON CONFLICT DO NOTHING;

    SELECT f.id INTO v_fact_id
    FROM public.facts f
    WHERE f.fact_kind = review.entity_kind::text::public.fact_kind
      AND f.entity_id = v_entity_id
      AND (
          (review.subject_catalog_issue_id IS NOT NULL
           AND f.subject_catalog_issue_id = review.subject_catalog_issue_id)
          OR (review.subject_catalog_series_id IS NOT NULL
              AND f.subject_catalog_series_id = review.subject_catalog_series_id)
      );

    -- The established GCD record key is the fact's GCD origin; the mechanism
    -- never manufactures one the admin has not recorded.
    INSERT INTO public.fact_sources (
        fact_id, source_kind, gcd_source_ref, source_record_ref, last_seen_at
    )
    VALUES (v_fact_id, 'gcd', v_ref, v_ref, now())
    ON CONFLICT (fact_id, source_kind, gcd_source_ref)
        WHERE gcd_source_ref IS NOT NULL
    DO UPDATE SET last_seen_at = EXCLUDED.last_seen_at,
                  source_record_ref = EXCLUDED.source_record_ref;

    UPDATE public.fact_tag_copy_reviews
    SET gcd_source_ref = v_ref,
        reviewed_by_user_id = p_admin_user_id,
        reviewed_at = COALESCE(reviewed_at, now()),
        copied_fact_id = v_fact_id,
        copied_at = COALESCE(copied_at, now()),
        reason = 'copied',
        updated_at = now()
    WHERE id = p_review_id;

    RETURN v_fact_id;
END;
$$;