//! Same-comic alias detection for Edit Series (#4654/#6242).
//!
//! An alias is a source-preserving alternative to creating a physical issue:
//! it is only valid when another owned series already holds that issue number
//! *and* both series share the same provider volume identity. A bare matching
//! number must never alias an unrelated comic.

use crate::{db, ApiError};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use tokio_postgres::Transaction;

/// A source-preserving alternative to creating a new physical issue (#4654).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct IssueEditAliasOffer {
    /// Issue number the reader asked to add.
    pub requested_issue_number: String,
    /// Existing identity-mapped issue that can be aliased instead.
    pub existing_issue_id: i32,
    pub existing_issue_number: String,
    /// Human-readable series the existing issue belongs to.
    pub series_title: String,
    /// Concrete identity evidence, not a generic duplicate warning.
    pub evidence: String,
}

/// Normalize a provider/volume pair so an edited series and a candidate issue
/// that belong to the same comic compare equal. Mirrors the
/// `issue_identity::normalize_volume` rule: Comic Vine series ids may carry a
/// `4050-` prefix and numeric ids compare by value (#6242).
fn volume_key(provider: &str, external_id: &str) -> Option<(String, String)> {
    let provider = provider.trim().to_ascii_lowercase();
    if provider.is_empty() {
        return None;
    }
    let external_id = external_id.trim();
    if provider == "comicvine" {
        let digits = external_id.strip_prefix("4050-").unwrap_or(external_id);
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(number) = digits.parse::<i64>() {
                return Some((provider, number.to_string()));
            }
        }
    }
    if external_id.is_empty() {
        return None;
    }
    Some((provider, external_id.to_string()))
}

/// Read `[[provider, external_id], ...]` volume evidence produced by the
/// identity queries into comparable keys.
fn volume_keys(values: &Value) -> HashSet<(String, String)> {
    values
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| volume_key(pair.get(0)?.as_str()?, pair.get(1)?.as_str()?))
        .collect()
}

/// Find requested numbers that already exist as identity-mapped issues of the
/// *same comic* in another owned series. A matching issue number alone is not
/// enough: without a shared provider volume identity an offer would alias an
/// unrelated comic (Alpha Flight #50 for X-Men Classic #50) and either block
/// the create on rejection or silently create nothing on acceptance (#6242).
/// The reader must explicitly accept a genuine offer before a physical
/// duplicate may be created (#4654).
pub(crate) async fn detect_alias_offers(
    tx: &Transaction<'_>,
    user_id: i32,
    thread_id: i32,
    numbers: &[String],
) -> Result<Vec<IssueEditAliasOffer>, ApiError> {
    if numbers.is_empty() {
        return Ok(Vec::new());
    }

    // Every provider volume that identifies the series being edited: a
    // confirmed thread series mapping, the catalog series fallback, and the
    // volume evidence of issues already in the thread. Set-based, never per row.
    let target_row = tx
        .query_one(
            "SELECT COALESCE(jsonb_agg(jsonb_build_array(provider, external_id)), '[]'::jsonb)
             FROM (
                 SELECT ei.provider, ei.external_id
                 FROM threads t
                 JOIN thread_external_series_mappings tesm
                   ON tesm.thread_id=t.id AND tesm.status='confirmed'
                 JOIN external_identities ei
                   ON ei.id=tesm.external_identity_id AND ei.entity_type='series'
                 WHERE t.id=$1 AND t.user_id=$2
                 UNION
                 SELECT ei.provider, ei.external_id
                 FROM threads t
                 JOIN catalog_series cs ON cs.id=t.catalog_series_id
                 JOIN external_identities ei
                   ON ei.id=cs.canonical_external_identity_id AND ei.entity_type='series'
                 WHERE t.id=$1 AND t.user_id=$2
                 UNION
                 SELECT ei.provider,
                        cv.volume_comicvine_id::text
                 FROM issues i
                 JOIN threads t ON t.id=i.thread_id AND t.user_id=$2
                 JOIN issue_external_identity_mappings m
                   ON m.issue_id=i.id AND m.status='confirmed'
                 JOIN external_identities ei
                   ON ei.id=m.external_identity_id AND ei.entity_type='issue'
                 JOIN comicvine_issues cv ON cv.external_identity_id=ei.id
                 WHERE i.thread_id=$1
                 UNION
                 SELECT ei.provider, ei.external_id
                 FROM issues i
                 JOIN threads t ON t.id=i.thread_id AND t.user_id=$2
                 JOIN catalog_issues ci ON ci.id=i.catalog_issue_id
                 JOIN catalog_series cs ON cs.id=ci.catalog_series_id
                 JOIN external_identities ei
                   ON ei.id=cs.canonical_external_identity_id AND ei.entity_type='series'
                 WHERE i.thread_id=$1
             ) volumes",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let target_volumes = volume_keys(&target_row.get::<_, Value>(0));
    if target_volumes.is_empty() {
        // The edited series has no identity evidence, so no candidate can be
        // proven to be the same comic. Never block a legitimate create (#6242).
        return Ok(Vec::new());
    }

    let rows = tx
        .query(
            "SELECT i.id, i.issue_number, t.title,
                    i.catalog_issue_id IS NOT NULL AS catalog_evidence,
                    EXISTS (
                        SELECT 1 FROM issue_external_identity_mappings m
                        WHERE m.issue_id=i.id AND m.status='confirmed'
                    ) AS mapping_evidence,
                    COALESCE((
                        SELECT jsonb_agg(jsonb_build_array(
                            ei.provider,
                            cv.volume_comicvine_id::text
                        ))
                        FROM issue_external_identity_mappings m
                        JOIN external_identities ei
                          ON ei.id=m.external_identity_id AND ei.entity_type='issue'
                        JOIN comicvine_issues cv ON cv.external_identity_id=ei.id
                        WHERE m.issue_id=i.id AND m.status='confirmed'
                    ), '[]'::jsonb) AS mapping_volumes,
                    COALESCE((
                        SELECT jsonb_agg(jsonb_build_array(ei.provider, ei.external_id))
                        FROM catalog_issues ci
                        JOIN catalog_series cs ON cs.id=ci.catalog_series_id
                        JOIN external_identities ei
                          ON ei.id=cs.canonical_external_identity_id AND ei.entity_type='series'
                        WHERE ci.id=i.catalog_issue_id
                    ), '[]'::jsonb) AS catalog_volumes
             FROM issues i
             JOIN threads t ON t.id=i.thread_id
             WHERE t.user_id=$1 AND i.thread_id<>$2 AND i.issue_number = ANY($3::text[])
             ORDER BY t.title, i.id",
            &[&user_id, &thread_id, &numbers],
        )
        .await
        .map_err(db::query_error)?;
    let mut offers: Vec<IssueEditAliasOffer> = Vec::new();
    for row in &rows {
        let number: String = row.get(1);
        if offers
            .iter()
            .any(|offer| offer.requested_issue_number == number)
        {
            continue;
        }
        let catalog_evidence: bool = row.get(3);
        let mapping_evidence: bool = row.get(4);
        // An alias must be backed by real identity evidence. Without it, a
        // same-number issue in another series is only a possible duplicate,
        // not a source-preserving alternative; offering it would block a
        // legitimate create because the UI requires acceptance (#4654).
        if !catalog_evidence && !mapping_evidence {
            continue;
        }
        let mut candidate_volumes = volume_keys(&row.get::<_, Value>(5));
        candidate_volumes.extend(volume_keys(&row.get::<_, Value>(6)));
        if candidate_volumes.is_disjoint(&target_volumes) {
            // Same number, different comic. The only correct result is to
            // create a new physical issue in the series being edited (#6242).
            continue;
        }
        let evidence = if catalog_evidence && mapping_evidence {
            "confirmed catalog identity and external mapping"
        } else if catalog_evidence {
            "confirmed catalog identity"
        } else {
            "confirmed external identity mapping"
        };
        offers.push(IssueEditAliasOffer {
            requested_issue_number: number.clone(),
            existing_issue_id: row.get(0),
            existing_issue_number: number,
            series_title: row.get(2),
            evidence: evidence.to_string(),
        });
    }
    Ok(offers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn volume_keys_normalize_comicvine_prefix_and_numeric_ids() {
        // The edited series and the mapped issue may spell the same Comic Vine
        // volume differently (#6242).
        assert_eq!(
            volume_key("comicvine", "4050-123"),
            volume_key("comicvine", "123")
        );
        assert_eq!(
            volume_key("ComicVine", " 123 "),
            Some(("comicvine".to_string(), "123".to_string()))
        );
        assert_ne!(
            volume_key("comicvine", "123"),
            volume_key("comicvine", "456")
        );
        assert_ne!(volume_key("comicvine", "123"), volume_key("cbl", "123"));
        assert_eq!(volume_key("comicvine", ""), None);
        assert_eq!(volume_key("", "123"), None);
    }

    #[test]
    fn volume_keys_read_mapped_and_catalog_identity_evidence() {
        let mapped = json!([["comicvine", "4050-123"], ["comicvine", "123"]]);
        let catalog = json!([["comicvine", "123"]]);
        let unrelated = json!([["comicvine", "999"]]);

        let mapped_keys = volume_keys(&mapped);
        assert_eq!(mapped_keys.len(), 1);
        assert!(mapped_keys.contains(&("comicvine".to_string(), "123".to_string())));
        assert!(volume_keys(&unrelated).is_disjoint(&mapped_keys));
        assert!(volume_keys(&catalog)
            .iter()
            .any(|key| mapped_keys.contains(key)));
        assert!(volume_keys(&Value::Null).is_empty());
    }
}
