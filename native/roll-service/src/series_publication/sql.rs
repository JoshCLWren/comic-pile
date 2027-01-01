//! SQL for the bounded series publication refresh (#7404).
//!
//! Kept beside the refresh module so `series_publication.rs` stays inside the
//! source-size contract.

/// One bounded batch of confirmed ComicVine series identities, least
/// recently checked first.
///
/// `checked_at` is the rotation cursor: every path that persists state stamps
/// it, and a skip that persists no provider change advances it through
/// [`TOUCH_SQL`], so a bounded batch cannot pin the same subset forever. The
/// one exception is a persisted no-match inside its weekly retry window: its
/// `checked_at` is the retry clock, so resetting it on every skip would
/// postpone the retry forever. That row leaves the batch when the retry runs.
pub(super) const SERIES_SQL: &str = r#"
WITH batch AS (
    SELECT m.thread_id, ei.id AS identity_id, ei.external_id,
           s.match_state, s.metron_series_id, s.provider_modified_at, s.checked_at
    FROM thread_external_series_mappings m
    JOIN external_identities ei ON ei.id = m.external_identity_id
    JOIN threads t ON t.id = m.thread_id
    LEFT JOIN series_publication_status s
      ON s.thread_id = m.thread_id AND s.external_identity_id = ei.id
    WHERE t.user_id = $1 AND m.status = 'confirmed'
      AND ei.provider = 'comicvine' AND ei.entity_type = 'series'
    ORDER BY s.checked_at ASC NULLS FIRST, ei.id, m.thread_id
    LIMIT $2
)
SELECT b.thread_id, b.identity_id, b.external_id,
       COALESCE(d.days, '[]'::json), b.match_state, b.metron_series_id,
       b.provider_modified_at, b.checked_at, d.latest_store,
       EXISTS (
           SELECT 1 FROM series_publication_status prior
           WHERE prior.external_identity_id = b.identity_id AND prior.match_state = 'matched'
             AND lower(btrim(prior.provider_status)) IN ('cancelled', 'canceled', 'complete', 'completed')
       ) AS confirmed_end
FROM batch b
LEFT JOIN LATERAL (
    SELECT json_agg(DISTINCT day) FILTER (WHERE day IS NOT NULL) AS days,
           MAX(sale) AS latest_store
    FROM (
        -- A variant/reprint must not restart the original issue's clock.
        -- A future cover month isn't a solicitation or an actual sale.
        SELECT CASE
                 WHEN COUNT(DISTINCT ci.store_date) = 1 THEN MIN(ci.store_date)
                 WHEN COUNT(ci.store_date) = 0 AND
                      COUNT(DISTINCT ci.cover_date) FILTER (WHERE ci.cover_date <= $3::date) = 1
                   THEN MIN(ci.cover_date) FILTER (WHERE ci.cover_date <= $3::date)
               END AS day,
               CASE WHEN COUNT(DISTINCT ci.store_date) = 1 THEN MIN(ci.store_date) END AS sale
        FROM comicvine_issues ci
        JOIN comicvine_volumes cv ON cv.comicvine_id = ci.volume_comicvine_id
        WHERE cv.external_identity_id = b.identity_id
        GROUP BY CASE WHEN btrim(ci.issue_number) ~ '^[0-9]+
                 CASE WHEN NULLIF(btrim(ci.issue_number), '') IS NULL THEN ci.comicvine_id END
    ) releases
) d ON true
ORDER BY b.checked_at ASC NULLS FIRST, b.identity_id, b.thread_id
"#;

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
WHERE series_publication_status.match_state <> 'matched'
   OR EXCLUDED.match_state = 'matched'
"#;

/// Advance the rotation cursor for a row the batch considered but did not
/// rewrite, without changing any provider field.
pub(super) const TOUCH_SQL: &str = r#"
UPDATE series_publication_status SET checked_at = NOW(), updated_at = NOW()
WHERE thread_id = $1 AND external_identity_id = $2
"#;

                      THEN COALESCE(NULLIF(ltrim(btrim(ci.issue_number), '0'), ''), '0')
                      ELSE NULLIF(lower(btrim(ci.issue_number)), '') END,
                 CASE WHEN NULLIF(btrim(ci.issue_number), '') IS NULL THEN ci.comicvine_id END
    ) releases
) d ON true
ORDER BY b.checked_at ASC NULLS FIRST, b.identity_id, b.thread_id
"#;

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
WHERE series_publication_status.match_state <> 'matched'
   OR EXCLUDED.match_state = 'matched'
"#;

/// Advance the rotation cursor for a row the batch considered but did not
/// rewrite, without changing any provider field.
pub(super) const TOUCH_SQL: &str = r#"
UPDATE series_publication_status SET checked_at = NOW(), updated_at = NOW()
WHERE thread_id = $1 AND external_identity_id = $2
"#;
