//! SQL for the bounded series publication refresh (#7404).
//!
//! Kept beside the refresh module so `series_publication.rs` stays inside the
//! source-size contract.

/// A trusted `active` row ages out once its own evidence date is older than
/// the configured window. It keeps that date and its provenance, so only newer
/// release evidence or a provider match replaces the resulting `inactive`.
pub(super) const AGE_SQL: &str = r#"
UPDATE series_publication_status s
SET fallback_activity = 'inactive', updated_at = NOW()
FROM threads t
WHERE t.id = s.thread_id AND ($1::int IS NULL OR t.user_id = $1)
  AND s.match_state <> 'matched' AND s.fallback_activity = 'active'
  AND s.fallback_source IN ('owner_confirmed', 'publisher_verified')
  AND s.fallback_newest_store_date <= $2::date - $3::int
"#;

/// One bounded batch of distinct confirmed ComicVine volumes, least recently
/// checked first, returned as one row per eligible thread mapping. `$1` limits
/// the batch to one reader; NULL selects across readers.
///
/// `checked_at` is the rotation cursor: every path that persists state stamps
/// it, and a skip that persists no provider change advances it through
/// [`TOUCH_SQL`], so a bounded batch cannot pin the same subset forever. The
/// one exception is a persisted no-match inside its weekly retry window: its
/// `checked_at` is the retry clock, so resetting it on every skip would
/// postpone the retry forever. A volume with nothing else due sorts last.
pub(super) const SERIES_SQL: &str = r#"
WITH mapping AS (
    SELECT m.thread_id, ei.id AS identity_id, ei.external_id, parsed.volume_id,
           COALESCE(parsed.volume_id, -ei.id::bigint) AS volume_key,
           s.match_state, s.metron_series_id, s.provider_status, s.provider_modified_at,
           s.checked_at, s.fallback_activity, s.fallback_source, s.fallback_newest_store_date,
           COALESCE(NOT $4::bool AND s.match_state = 'none'
                    AND s.checked_at > NOW() - make_interval(days => $6::int), false) AS waiting
    FROM thread_external_series_mappings m
    JOIN external_identities ei ON ei.id = m.external_identity_id
    JOIN threads t ON t.id = m.thread_id
    CROSS JOIN LATERAL (
        SELECT CASE WHEN regexp_replace(btrim(ei.external_id), '^4050-', '') ~ '^0*[1-9][0-9]{0,9}$'
                    THEN regexp_replace(btrim(ei.external_id), '^4050-', '')::bigint
               END AS volume_id
    ) parsed
    LEFT JOIN series_publication_status s
      ON s.thread_id = m.thread_id AND s.external_identity_id = ei.id
    WHERE ($1::int IS NULL OR t.user_id = $1) AND m.status = 'confirmed'
      AND ei.provider = 'comicvine' AND ei.entity_type = 'series'
), eligible AS (
    SELECT * FROM mapping mp
    WHERE $4::bool OR NOT COALESCE((
        (mp.match_state <> 'matched' AND mp.fallback_activity = 'inactive'
         AND (mp.fallback_source IN ('owner_confirmed', 'publisher_verified')
              OR mp.fallback_newest_store_date <= $3::date - $5::int))
        OR (mp.match_state = 'matched'
            AND lower(btrim(mp.provider_status)) IN ('cancelled', 'canceled', 'complete', 'completed'))
    ) AND NOT EXISTS (
        SELECT 1 FROM comicvine_issues ci
        WHERE ci.volume_comicvine_id = mp.volume_id
          AND COALESCE(ci.store_date,
                       CASE WHEN ci.cover_date <= $3::date THEN ci.cover_date END) > $3::date - $5::int
          AND COALESCE(ci.store_date,
                       CASE WHEN ci.cover_date <= $3::date THEN ci.cover_date END)
               > COALESCE(mp.fallback_newest_store_date, $3::date - $5::int)
    ), false)
), batch AS (
    SELECT volume_key, volume_id,
           ROW_NUMBER() OVER (ORDER BY
               bool_and(waiting) OR volume_id IS NULL,
               MIN(COALESCE(checked_at, '-infinity'::timestamptz)) FILTER (WHERE NOT waiting),
               MIN(identity_id), MIN(thread_id)) AS slot
    FROM eligible
    GROUP BY volume_key, volume_id
    ORDER BY slot
    LIMIT $2
), release AS (
    -- A variant or reprint must not restart the original issue's clock, so each
    -- issue number counts once, on its earliest day. A future cover month isn't
    -- a solicitation or an actual sale.
    SELECT ci.volume_comicvine_id AS volume_id,
           COALESCE(MIN(ci.store_date),
                    MIN(ci.cover_date) FILTER (WHERE ci.cover_date <= $3::date)) AS day,
           MIN(ci.store_date) AS sale
    FROM comicvine_issues ci
    WHERE ci.volume_comicvine_id IN (SELECT volume_id FROM batch)
    GROUP BY ci.volume_comicvine_id,
             CASE WHEN btrim(ci.issue_number) ~ '^[0-9]+$'
                  THEN COALESCE(NULLIF(ltrim(btrim(ci.issue_number), '0'), ''), '0')
                  ELSE NULLIF(lower(btrim(ci.issue_number)), '') END,
             CASE WHEN NULLIF(btrim(ci.issue_number), '') IS NULL THEN ci.comicvine_id END
), history AS (
    SELECT volume_id, json_agg(DISTINCT day) FILTER (WHERE day IS NOT NULL) AS days,
           MAX(sale) AS latest_store
    FROM release
    GROUP BY volume_id
)
SELECT b.slot, e.thread_id, e.identity_id, e.external_id,
       COALESCE(h.days, '[]'::json), e.match_state, e.metron_series_id,
       e.provider_modified_at, h.latest_store, e.waiting,
       EXISTS (
           SELECT 1 FROM series_publication_status prior
           JOIN external_identities pe ON pe.id = prior.external_identity_id
           WHERE pe.provider = 'comicvine' AND pe.entity_type = 'series'
             AND pe.external_id IN (b.volume_id::text, '4050-' || b.volume_id::text)
             AND prior.match_state = 'matched'
             AND lower(btrim(prior.provider_status)) IN ('cancelled', 'canceled', 'complete', 'completed')
       ) AS confirmed_end
FROM batch b
JOIN eligible e ON e.volume_key = b.volume_key
LEFT JOIN history h ON h.volume_id = b.volume_id
ORDER BY b.slot, e.identity_id, e.thread_id
"#;

/// Insert or rewrite one row. A provider match always wins. Otherwise an
/// owner- or publisher-verified row is replaced only by newer positive release
/// evidence; a verified `active` row with no date of its own can also be closed
/// by release evidence that is past the inactivity window.
pub(super) const UPSERT_SQL: &str = r#"
INSERT INTO series_publication_status (
  thread_id, external_identity_id, provider, match_state, metron_series_id,
  provider_status, year_end, issue_count, series_type, provider_modified_at,
  next_issue_number, next_store_date, next_foc_date,
  fallback_activity, fallback_source, fallback_newest_store_date,
  fallback_gap_days, checked_at, updated_at
) VALUES (
  $1, $2, 'metron', $3, $4, $5, $6, $7, $8, $9, $10, $11, $12,
  $13, 'comicvine_release_gap', $14, $15, $16, NOW()
)
ON CONFLICT (thread_id, external_identity_id) DO UPDATE SET
  provider = EXCLUDED.provider,
  match_state = EXCLUDED.match_state,
  metron_series_id = EXCLUDED.metron_series_id,
  provider_status = EXCLUDED.provider_status,
  year_end = EXCLUDED.year_end,
  issue_count = EXCLUDED.issue_count,
  series_type = EXCLUDED.series_type,
  provider_modified_at = EXCLUDED.provider_modified_at,
  next_issue_number = EXCLUDED.next_issue_number,
  next_store_date = EXCLUDED.next_store_date,
  next_foc_date = EXCLUDED.next_foc_date,
  fallback_activity = EXCLUDED.fallback_activity,
  fallback_source = EXCLUDED.fallback_source,
  fallback_newest_store_date = EXCLUDED.fallback_newest_store_date,
  fallback_gap_days = EXCLUDED.fallback_gap_days,
  checked_at = EXCLUDED.checked_at,
  updated_at = NOW()
WHERE EXCLUDED.match_state = 'matched'
   OR (series_publication_status.match_state <> 'matched'
       AND (series_publication_status.fallback_source NOT IN ('owner_confirmed', 'publisher_verified')
            OR (EXCLUDED.fallback_activity = 'active'
                AND (series_publication_status.fallback_newest_store_date IS NULL
                     OR EXCLUDED.fallback_newest_store_date
                        > series_publication_status.fallback_newest_store_date))
            OR (EXCLUDED.fallback_activity = 'inactive'
                AND series_publication_status.fallback_activity = 'active'
                AND series_publication_status.fallback_newest_store_date IS NULL)))
"#;

/// Advance the rotation cursor for a row the batch considered but did not
/// rewrite, without changing any provider field.
pub(super) const TOUCH_SQL: &str = r#"
UPDATE series_publication_status SET checked_at = NOW(), updated_at = NOW()
WHERE thread_id = $1 AND external_identity_id = $2
"#;
