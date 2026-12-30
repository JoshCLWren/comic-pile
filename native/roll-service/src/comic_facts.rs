//! Shared reader for comic-fact assertions (#8269, part of #7575).
//!
//! This is the only reader entry point for facts attached to a catalog comic.
//! It returns the visible facts for one catalog issue: the issue's own facts and
//! its series' facts, with entity/role identity, subject scope, every
//! non-suppressed source assertion, and admin correction context.
//!
//! Visibility rules (docs/COMIC_FACTS_DESIGN.md):
//! - a whole-fact hide (`is_correction` true, null target) excludes the fact;
//! - a source-targeted correction suppresses only that source assertion;
//! - a fact is visible only while at least one supporting assertion remains
//!   unsuppressed.
//!
//! One SQL statement, index-path under `enable_seqscan = off`.

use crate::ApiError;
use chrono::{DateTime, Utc};
use deadpool_postgres::GenericClient;

/// Which catalog subject a fact is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactSubjectScope {
    Issue,
    Series,
}

impl FactSubjectScope {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Series => "series",
        }
    }
}

/// A non-suppressed source assertion (or a correction row kept as context) for a
/// visible fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComicFactSource {
    pub source_row_id: i64,
    pub source_kind: String,
    pub source_record_ref: Option<String>,
    pub comicvine_issue_external_identity_id: Option<i32>,
    pub comicvine_series_external_identity_id: Option<i32>,
    pub gcd_source_ref: Option<String>,
    pub metron_source_row_id: Option<i64>,
    pub file_scan_ref: Option<String>,
    pub admin_user_id: Option<i32>,
    pub last_seen_at: DateTime<Utc>,
    pub is_correction: bool,
    pub target_source_kind: Option<String>,
    pub target_record_ref: Option<String>,
    pub note: Option<String>,
}

/// One visible fact with its supporting sources and correction context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComicFact {
    pub fact_id: i64,
    pub subject_scope: FactSubjectScope,
    pub subject_catalog_issue_id: Option<i64>,
    pub subject_catalog_series_id: Option<i64>,
    pub entity_id: i64,
    pub entity_kind: String,
    pub entity_display_name: String,
    pub fact_kind: String,
    pub role: Option<String>,
    /// Non-suppressed supporting assertions and correction context rows.
    pub sources: Vec<ComicFactSource>,
}

/// Load the visible facts for `catalog_issue_id` (its own and its series').
///
/// Returns an empty vector when the catalog issue does not exist. Source rows
/// are ordered deterministically; supporting assertions and correction context
/// are both returned so callers can render provenance and "corrected by admin"
/// state without a second reader.
pub async fn comic_facts_for_issue(
    client: &impl GenericClient,
    catalog_issue_id: i64,
) -> Result<Vec<ComicFact>, ApiError> {
    let rows = client
        .query(COMIC_FACTS_SQL, &[&catalog_issue_id])
        .await
        .map_err(crate::db::query_error)?;
    Ok(group_rows(rows))
}

pub const COMIC_FACTS_SQL: &str = r#"
WITH target AS (
    SELECT ci.id AS issue_id, ci.catalog_series_id AS series_id
    FROM catalog_issues ci
    WHERE ci.id = $1
),
candidate_facts AS (
    SELECT f.id, f.subject_catalog_issue_id, f.subject_catalog_series_id,
           f.entity_id, f.role, f.fact_kind, f.created_at
    FROM facts f
    JOIN target t ON f.subject_catalog_issue_id = t.issue_id
    UNION ALL
    SELECT f.id, f.subject_catalog_issue_id, f.subject_catalog_series_id,
           f.entity_id, f.role, f.fact_kind, f.created_at
    FROM facts f
    JOIN target t ON f.subject_catalog_series_id = t.series_id
    WHERE t.series_id IS NOT NULL
),
hidden AS (
    SELECT fs.fact_id
    FROM fact_sources fs
    JOIN candidate_facts cf ON cf.id = fs.fact_id
    WHERE fs.is_correction = true
      AND fs.target_source_kind IS NULL
      AND fs.target_record_ref IS NULL
),
suppressed AS (
    SELECT fs.fact_id, fs.target_source_kind, fs.target_record_ref
    FROM fact_sources fs
    JOIN candidate_facts cf ON cf.id = fs.fact_id
    WHERE fs.is_correction = true
      AND fs.target_source_kind IS NOT NULL
      AND fs.target_record_ref IS NOT NULL
),
visible_facts AS (
    SELECT cf.*
    FROM candidate_facts cf
    WHERE NOT EXISTS (SELECT 1 FROM hidden h WHERE h.fact_id = cf.id)
      AND EXISTS (
          SELECT 1
          FROM fact_sources fs
          WHERE fs.fact_id = cf.id
            AND fs.is_correction = false
            AND NOT EXISTS (
                SELECT 1
                FROM suppressed s
                WHERE s.fact_id = fs.fact_id
                  AND s.target_source_kind = fs.source_kind
                  AND s.target_record_ref = fs.source_record_ref
            )
      )
)
SELECT
    vf.id AS fact_id,
    CASE WHEN vf.subject_catalog_issue_id IS NOT NULL THEN 'issue' ELSE 'series' END
        AS subject_scope,
    vf.subject_catalog_issue_id,
    vf.subject_catalog_series_id,
    vf.entity_id,
    e.kind::text AS entity_kind,
    e.display_name AS entity_display_name,
    vf.fact_kind::text AS fact_kind,
    vf.role,
    fs.id AS source_row_id,
    fs.source_kind::text AS source_kind,
    fs.source_record_ref,
    fs.comicvine_issue_external_identity_id,
    fs.comicvine_series_external_identity_id,
    fs.gcd_source_ref,
    fs.metron_source_row_id,
    fs.file_scan_ref,
    fs.admin_user_id,
    fs.last_seen_at,
    fs.is_correction,
    fs.target_source_kind::text AS target_source_kind,
    fs.target_record_ref,
    fs.note
FROM visible_facts vf
JOIN entities e ON e.id = vf.entity_id
JOIN fact_sources fs ON fs.fact_id = vf.id
WHERE fs.is_correction = true
   OR NOT EXISTS (
        SELECT 1
        FROM suppressed s
        WHERE s.fact_id = fs.fact_id
          AND s.target_source_kind = fs.source_kind
          AND s.target_record_ref = fs.source_record_ref
      )
ORDER BY
    CASE WHEN vf.subject_catalog_issue_id IS NOT NULL THEN 0 ELSE 1 END,
    vf.fact_kind::text,
    e.display_name,
    vf.id,
    fs.is_correction,
    fs.id
"#;

fn group_rows(rows: Vec<tokio_postgres::Row>) -> Vec<ComicFact> {
    let mut facts: Vec<ComicFact> = Vec::new();
    for row in rows {
        let fact_id: i64 = row.get("fact_id");
        let source = ComicFactSource {
            source_row_id: row.get("source_row_id"),
            source_kind: row.get("source_kind"),
            source_record_ref: row.get("source_record_ref"),
            comicvine_issue_external_identity_id: row.get("comicvine_issue_external_identity_id"),
            comicvine_series_external_identity_id: row
                .get("comicvine_series_external_identity_id"),
            gcd_source_ref: row.get("gcd_source_ref"),
            metron_source_row_id: row.get("metron_source_row_id"),
            file_scan_ref: row.get("file_scan_ref"),
            admin_user_id: row.get("admin_user_id"),
            last_seen_at: row.get("last_seen_at"),
            is_correction: row.get("is_correction"),
            target_source_kind: row.get("target_source_kind"),
            target_record_ref: row.get("target_record_ref"),
            note: row.get("note"),
        };

        if let Some(last) = facts.last_mut().filter(|f| f.fact_id == fact_id) {
            last.sources.push(source);
            continue;
        }

        let subject_scope = match row.get::<_, &str>("subject_scope") {
            "series" => FactSubjectScope::Series,
            _ => FactSubjectScope::Issue,
        };
        facts.push(ComicFact {
            fact_id,
            subject_scope,
            subject_catalog_issue_id: row.get("subject_catalog_issue_id"),
            subject_catalog_series_id: row.get("subject_catalog_series_id"),
            entity_id: row.get("entity_id"),
            entity_kind: row.get("entity_kind"),
            entity_display_name: row.get("entity_display_name"),
            fact_kind: row.get("fact_kind"),
            role: row.get("role"),
            sources: vec![source],
        });
    }
    facts
}
