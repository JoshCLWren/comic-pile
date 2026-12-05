-- One observation per owned, currently read issue and feature. Use the latest
-- non-undone issue rating, not a thread's last rating or a dice companion.
WITH rated AS (
    SELECT DISTINCT ON (i.id) i.id AS issue_id, i.thread_id, e.rating
    FROM events e
    JOIN issues i ON i.id = e.issue_id
    JOIN threads t ON t.id = i.thread_id
    WHERE t.user_id = $1 AND e.user_id = $1 AND i.status = 'read'
      AND e.type = 'rate' AND e.rating BETWEEN 1 AND 5
      AND e.context->>'undone_by_snapshot_id' IS NULL
      AND e.context->>'dice_command_key' IS NULL
    ORDER BY i.id, e.timestamp DESC, e.id DESC
), baseline AS (
    SELECT avg(rating) AS rating FROM rated
), metadata AS (
    SELECT r.*, x.metadata_json::jsonb AS issue_meta,
           (SELECT sx.metadata_json::jsonb
            FROM thread_external_series_mappings sm
            JOIN external_identities sx ON sx.id = sm.external_identity_id
            WHERE sm.thread_id = r.thread_id AND sm.status = 'confirmed'
              AND sx.provider = 'comicvine'
            ORDER BY sm.updated_at DESC, sm.id DESC LIMIT 1) AS series_meta
    FROM rated r
    JOIN issue_external_identity_mappings m ON m.issue_id = r.issue_id
    JOIN external_identities x ON x.id = m.external_identity_id
    WHERE m.status = 'confirmed' AND x.provider = 'comicvine'
      AND x.entity_type = 'issue'
), raw_features AS (
    SELECT m.issue_id, m.thread_id, m.rating, f.signal_type,
           CASE WHEN f.signal_type = 'creator'
                     AND NULLIF(btrim(ref.value->>'role'), '') IS NOT NULL
                THEN 'creator:' || btrim(ref.value->>'role') || ':' || (ref.value->>'id')
                ELSE f.signal_type || ':' || (ref.value->>'id') END AS external_key,
           btrim(ref.value->>'name') AS display_name
    FROM metadata m
    CROSS JOIN LATERAL (VALUES
        ('creator', m.issue_meta->'creator_credits'),
        ('character', m.issue_meta->'characters'),
        ('team', m.issue_meta->'teams'),
        ('publisher', jsonb_build_array(m.series_meta->'publisher'))
    ) AS f(signal_type, refs)
    CROSS JOIN LATERAL jsonb_array_elements(
        CASE WHEN jsonb_typeof(f.refs) = 'array' THEN f.refs ELSE '[]'::jsonb END
    ) AS ref(value)
    WHERE ref.value->>'id' ~ '^[0-9]+$'
      AND NULLIF(btrim(ref.value->>'name'), '') IS NOT NULL
    UNION ALL
    SELECT issue_id, thread_id, rating, 'era',
           'era:' || year, year
    FROM metadata
    CROSS JOIN LATERAL (
        SELECT left(COALESCE(NULLIF(issue_meta->>'cover_date', ''),
                             NULLIF(issue_meta->>'store_date', ''),
                             series_meta->>'start_year'), 4) AS year
    ) AS publication
    WHERE year ~ '^[0-9]{4}$'
), observations AS (
    SELECT issue_id, thread_id, rating, signal_type, external_key,
           min(display_name) AS display_name
    FROM raw_features
    WHERE length(external_key) <= 255 AND length(display_name) <= 200
    GROUP BY issue_id, thread_id, rating, signal_type, external_key
), aggregates AS (
    SELECT signal_type, external_key, min(display_name) AS display_name,
           count(*)::int AS evidence_count,
           count(DISTINCT thread_id)::int AS distinct_thread_count,
           avg(o.rating - b.rating) AS delta,
           avg(abs(o.rating - b.rating)) AS absolute_delta
    FROM observations o CROSS JOIN baseline b
    GROUP BY signal_type, external_key
), samples AS (
    SELECT *, evidence_count::double precision
        * (1.0 + (distinct_thread_count - 1) * 0.25) AS effective_sample
    FROM aggregates
), inferred AS (
    SELECT signal_type, external_key, display_name, evidence_count,
           distinct_thread_count, greatest(-1.0, least(1.0, delta / 4.0)) AS affinity,
           effective_sample / (effective_sample + 2.0)
             * CASE WHEN absolute_delta = 0 THEN 1.0
                    ELSE least(1.0, abs(delta) / absolute_delta) END AS confidence
    FROM samples
), refreshed AS (
    INSERT INTO taste_signals (
        user_id, signal_type, external_key, display_name, affinity_estimate,
        evidence_count, distinct_thread_count, confidence,
        first_observed_at, last_observed_at, created_at, updated_at
    )
    SELECT $1, signal_type, external_key, display_name, affinity,
           evidence_count, distinct_thread_count, confidence, now(), now(), now(), now()
    FROM inferred
    ORDER BY signal_type, external_key
    ON CONFLICT (user_id, signal_type, external_key) DO UPDATE SET
        display_name = EXCLUDED.display_name,
        affinity_estimate = EXCLUDED.affinity_estimate,
        evidence_count = EXCLUDED.evidence_count,
        distinct_thread_count = EXCLUDED.distinct_thread_count,
        confidence = EXCLUDED.confidence,
        first_observed_at = COALESCE(taste_signals.first_observed_at, now()),
        last_observed_at = now(),
        updated_at = now()
    WHERE (taste_signals.display_name, taste_signals.affinity_estimate,
           taste_signals.evidence_count, taste_signals.distinct_thread_count,
           taste_signals.confidence, taste_signals.first_observed_at IS NULL)
        IS DISTINCT FROM
          (EXCLUDED.display_name, EXCLUDED.affinity_estimate,
           EXCLUDED.evidence_count, EXCLUDED.distinct_thread_count,
           EXCLUDED.confidence, false)
)
-- Evidence removed by undo, unreading, or remapping must not keep qualifying.
-- Keep IDs, explicit verdicts, and all prompt/dismissal timestamps intact.
UPDATE taste_signals t
SET affinity_estimate = NULL, confidence = NULL, evidence_count = 0,
    distinct_thread_count = 0, updated_at = now()
WHERE t.user_id = $1 AND t.first_observed_at IS NOT NULL
  AND t.evidence_count <> 0
  AND NOT EXISTS (
      SELECT 1 FROM inferred i
      WHERE i.signal_type = t.signal_type AND i.external_key = t.external_key
  )
