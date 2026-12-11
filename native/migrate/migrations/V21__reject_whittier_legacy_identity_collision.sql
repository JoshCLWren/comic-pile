SET LOCAL search_path TO pg_catalog, public;

-- #6517: these are different stories, not duplicate readings. Publisher evidence:
-- https://digital.darkhorse.com/books/c88db549e62f4166bee7e0c47dd1a443/hellboy-and-the-bprd-old-man-whittier
-- Creator confirms Legacy was an eight-page USA Today story:
-- https://www.bldgblog.com/2011/02/ruin-space-and-shadow-an-interview-with-mike-mignola/
-- CV 934763 is Old Man Whittier #1, volume 143914 (2022). No verified standalone
-- Legacy CV identity exists in our cache. Do NOT substitute a collection ID.
DO $$
DECLARE
    bad_identity integer;
BEGIN
    PERFORM pg_advisory_xact_lock(699001,1);
    -- Numeric IDs alone do not identify this collection on other installations.
    IF NOT EXISTS (SELECT FROM public.threads WHERE id=16752 AND user_id=1
                   AND title='Hellboy: The Whittier Legacy (2010)')
       AND NOT EXISTS (SELECT FROM public.issue_external_identity_mappings m
           JOIN public.external_identities e ON e.id=m.external_identity_id
           WHERE m.issue_id=99851 AND e.provider='comicvine'
             AND e.entity_type='issue' AND e.external_id='934763') THEN
        RETURN;
    END IF;
    -- Stable reviewed owner/issue/thread pairs and the exact provider claim
    -- are the proof; the user may rename either thread.
    PERFORM 1 FROM public.issues WHERE id IN (99851,117674) ORDER BY id FOR UPDATE;
    SELECT id INTO bad_identity FROM public.external_identities
    WHERE provider='comicvine' AND entity_type='issue' AND external_id='934763'
      AND public.cached_comicvine_volume(metadata_json)='143914'
      AND metadata_json->>'issue_number'='1';
    IF bad_identity IS NULL OR NOT EXISTS (
        SELECT FROM public.issues i JOIN public.issue_external_identity_mappings m ON m.issue_id=i.id
        JOIN public.threads t ON t.id=i.thread_id
        WHERE i.id=99851 AND i.thread_id=16752 AND i.issue_number='1' AND i.status='read'
          AND t.user_id=1
          AND m.external_identity_id=bad_identity AND m.status IN ('confirmed','rejected')
    ) OR NOT EXISTS (
        SELECT FROM public.issues i JOIN public.issue_external_identity_mappings m ON m.issue_id=i.id
        JOIN public.threads t ON t.id=i.thread_id
        WHERE i.id=117674 AND i.thread_id=18997 AND i.issue_number='1' AND t.user_id=1
          AND m.external_identity_id=bad_identity AND m.status='confirmed'
    ) THEN
        RAISE EXCEPTION 'Whittier #6517 identity preflight failed';
    END IF;
    IF EXISTS (
        SELECT FROM public.issues i JOIN public.global_comicvine_issue_mappings g ON g.id=i.global_issue_mapping_id
        WHERE i.id=99851 AND g.external_identity_id<>bad_identity
    ) OR EXISTS (
        SELECT FROM public.issue_external_identity_mappings m
        WHERE m.issue_id=99851 AND m.status='confirmed' AND m.external_identity_id<>bad_identity
    ) THEN
        RAISE EXCEPTION 'Whittier #6517 identity changed since review';
    END IF;
    UPDATE public.issue_external_identity_mappings SET status='rejected',updated_at=now(),
        rejection_reason='Reviewed #6517: CV934763 is Old Man Whittier (2022), not The Whittier Legacy (2010); no verified replacement'
    WHERE issue_id=99851 AND external_identity_id=bad_identity AND status='confirmed';
    UPDATE public.issues SET global_issue_mapping_id=NULL
    WHERE id=99851 AND global_issue_mapping_id IS NOT NULL;
    -- Retain the claim/evidence and shared provider/global records. Never update
    -- status, read_at, events, ratings, CBL positions, or Old Man Whittier.
END $$;
