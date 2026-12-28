//! Metron issue-fact lookup: resolve a ComicVine issue to a Metron issue and
//! read the publishing facts the library backfill persists.

use super::{get_json, integer, positive_id, provider_day, result_rows, text, MetronFailure};
use crate::outbound::OutboundHttp;
use serde_json::Value;
use std::sync::Arc;

/// Publishing facts for one Metron issue, matched by a shared provider id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetronIssueFacts {
    pub metron_issue_id: i64,
    pub price: Option<String>,
    pub page_count: Option<i32>,
    pub upc: Option<String>,
    pub sku: Option<String>,
    /// Metron `foc_date` (final order cutoff / order cutoff date).
    pub order_cutoff_date: Option<String>,
    pub store_date: Option<String>,
    /// Grand Comics Database issue id, kept as the external-id text.
    pub gcd_issue_key: Option<String>,
    pub variant_metron_issue_ids: Vec<i64>,
    pub reprint_metron_issue_ids: Vec<i64>,
}

fn decimal_text(value: Option<&Value>) -> Option<String> {
    let raw = value?;
    if let Some(text) = raw.as_str() {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let number = trimmed.parse::<f64>().ok()?;
        if !number.is_finite() || number < 0.0 {
            return None;
        }
        return Some(trimmed.to_owned());
    }
    let number = raw.as_f64()?;
    if !number.is_finite() || number < 0.0 {
        return None;
    }
    // Preserve the JSON number's representation when possible.
    let rendered = raw.to_string();
    if rendered.contains('e') || rendered.contains('E') {
        let fixed = format!("{number:.2}");
        return Some(fixed.trim_end_matches('0').trim_end_matches('.').to_owned());
    }
    Some(rendered)
}

fn id_list(value: Option<&Value>) -> Vec<i64> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            if let Some(id) = positive_id(entry) {
                return Some(id);
            }
            entry
                .as_i64()
                .or_else(|| entry.as_str().and_then(|text| text.trim().parse().ok()))
                .filter(|id| *id > 0)
        })
        .collect()
}

fn issue_facts_from_value(value: &Value) -> Option<MetronIssueFacts> {
    let metron_issue_id = positive_id(value)?;
    let gcd_issue_key = value.get("gcd_id").and_then(|raw| {
        raw.as_i64()
            .filter(|id| *id > 0)
            .map(|id| id.to_string())
            .or_else(|| {
                raw.as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()))
                    .map(str::to_owned)
            })
    });
    let mut variant_metron_issue_ids = id_list(value.get("variants"));
    variant_metron_issue_ids.sort_unstable();
    variant_metron_issue_ids.dedup();
    let mut reprint_metron_issue_ids = id_list(value.get("reprints"));
    reprint_metron_issue_ids.sort_unstable();
    reprint_metron_issue_ids.dedup();
    Some(MetronIssueFacts {
        metron_issue_id,
        price: decimal_text(value.get("price")),
        page_count: integer(value.get("page")).or_else(|| integer(value.get("page_count"))),
        upc: text(value.get("upc")),
        sku: text(value.get("sku")),
        order_cutoff_date: provider_day(value.get("foc_date")),
        store_date: provider_day(value.get("store_date"))
            .or_else(|| provider_day(value.get("cover_date"))),
        gcd_issue_key,
        variant_metron_issue_ids,
        reprint_metron_issue_ids,
    })
}

/// Resolve one Metron issue id by ComicVine issue id.
/// `Ok(None)` is a real no-match answer (the caller persists it).
pub(crate) async fn lookup_issue_id_by_comicvine_id(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    comicvine_issue_id: u32,
) -> Result<Option<i64>, MetronFailure> {
    let listing = get_json(
        outbound,
        &format!("issue/?cv_id={comicvine_issue_id}"),
        api_key,
    )
    .await?;
    Ok(result_rows(&listing)
        .iter()
        .find_map(|row| positive_id(row)))
}

/// Fetch one Metron issue's publishing facts by Metron issue id.
pub(crate) async fn get_issue_facts(
    outbound: &Arc<dyn OutboundHttp>,
    api_key: &str,
    metron_issue_id: i64,
) -> Result<MetronIssueFacts, MetronFailure> {
    let detail = get_json(outbound, &format!("issue/{metron_issue_id}/"), api_key).await?;
    let matching = result_rows(&detail)
        .into_iter()
        .find(|row| positive_id(row) == Some(metron_issue_id))
        .cloned();
    let detail_row = matching.unwrap_or(detail);
    issue_facts_from_value(&detail_row).ok_or(MetronFailure::InvalidResponse)
}
