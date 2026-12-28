//! SQL for Metron issue-fact backfill (#7807).

/// Confirmed ComicVine issue identities not finished by a prior backfill run.
///
/// "Finished" means a matched fact row exists or the backfill state records a
/// confirmed miss. Misses are retried after 30 days, never every day. The batch
/// is ordered by least recently checked so it can stop and resume without
/// repeating finished comics. LIMIT keeps reads bounded to one batch (#7616).
pub(super) const CANDIDATES_SQL: &str = r#"
SELECT e.id, e.external_id
FROM external_identities e
LEFT JOIN metron_issue_backfill_state s ON s.external_identity_id = e.id
WHERE e.provider = 'comicvine'
  AND e.entity_type = 'issue'
  AND EXISTS (
    SELECT 1
    FROM issue_external_identity_mappings m
    JOIN issues i ON i.id = m.issue_id AND i.merged_into_issue_id IS NULL
    WHERE m.external_identity_id = e.id AND m.status = 'confirmed'
  )
  AND NOT EXISTS (
    SELECT 1 FROM metron_issue_facts f WHERE f.external_identity_id = e.id
  )
  AND (s.external_identity_id IS NULL
       OR (s.match_state = 'none' AND s.checked_at < now() - interval '30 days'))
ORDER BY s.checked_at ASC NULLS FIRST, e.id
LIMIT $1
"#;

pub(super) const UPSERT_MATCHED_FACT_SQL: &str = r#"
INSERT INTO metron_issue_facts (
    external_identity_id, metron_issue_key, price, page_count, upc, sku,
    order_cutoff_date, store_date, gcd_issue_key, refreshed_at
) VALUES ($1, $2, $3::text::numeric, $4, $5, $6, $7::text::date, $8::text::date, $9, now())
ON CONFLICT (external_identity_id) DO UPDATE SET
    metron_issue_key = EXCLUDED.metron_issue_key,
    price = EXCLUDED.price,
    page_count = EXCLUDED.page_count,
    upc = EXCLUDED.upc,
    sku = EXCLUDED.sku,
    order_cutoff_date = EXCLUDED.order_cutoff_date,
    store_date = EXCLUDED.store_date,
    gcd_issue_key = EXCLUDED.gcd_issue_key,
    refreshed_at = now()
"#;

pub(super) const DELETE_VARIANTS_SQL: &str =
    "DELETE FROM metron_issue_variants WHERE external_identity_id = $1";
pub(super) const INSERT_VARIANT_SQL: &str = r#"
INSERT INTO metron_issue_variants (external_identity_id, variant_metron_issue_id)
VALUES ($1, $2)
ON CONFLICT DO NOTHING
"#;
pub(super) const DELETE_REPRINTS_SQL: &str =
    "DELETE FROM metron_issue_reprints WHERE external_identity_id = $1";
pub(super) const INSERT_REPRINT_SQL: &str = r#"
INSERT INTO metron_issue_reprints (external_identity_id, reprint_metron_issue_id)
VALUES ($1, $2)
ON CONFLICT DO NOTHING
"#;

pub(super) const UPSERT_STATE_SQL: &str = r#"
INSERT INTO metron_issue_backfill_state (
    external_identity_id, match_state, metron_issue_key, checked_at, updated_at
) VALUES ($1, $2, $3, now(), now())
ON CONFLICT (external_identity_id) DO UPDATE SET
    match_state = EXCLUDED.match_state,
    metron_issue_key = EXCLUDED.metron_issue_key,
    checked_at = now(),
    updated_at = now()
"#;
