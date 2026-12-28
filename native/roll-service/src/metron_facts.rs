//! Metron publishing facts projected onto the comic-details read (#7808).
//!
//! Metron facts live in typed sidecar tables written by the bounded backfill
//! (#7806, #7807) and are joined by the exact issue's confirmed ComicVine
//! identity. Reading them inside the existing single owner-scoped
//! `GET /api/v2/issues/{issue_id}/comicvine` statement keeps opening a comic
//! to one request and one folded authentication, inside the #7616 budget.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// Cap related Metron issue ids per list so one response cannot grow without
/// bound (#7616). The SQL fragment in `comicvine_issue` uses `$5` for this.
pub(crate) const MAX_RELATED_IDS: usize = 100;

/// Publishing facts about one issue from Metron, displayed on the comic's
/// details with a Metron attribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct MetronIssueFactsResponse {
    /// Metron's remote issue identifier.
    pub metron_issue_id: i64,
    /// Decimal price string (USD), preserving the stored precision.
    pub price: Option<String>,
    pub page_count: Option<i32>,
    /// Barcode: UPC when known, otherwise SKU, preserving leading zeros.
    pub barcode: Option<String>,
    /// Related Metron issue identifiers for variants.
    pub variants: Vec<i64>,
    /// Related Metron issue identifiers for reprints.
    pub reprints: Vec<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facts_decode_with_leading_zero_barcode_and_nullable_values() {
        let facts: MetronIssueFactsResponse = serde_json::from_str(
            r#"{
                "metron_issue_id": 9001,
                "price": "3.99",
                "page_count": 32,
                "barcode": "001234567890",
                "variants": [9002, 9003],
                "reprints": [9100]
            }"#,
        )
        .unwrap();
        assert_eq!(
            facts,
            MetronIssueFactsResponse {
                metron_issue_id: 9001,
                price: Some("3.99".to_owned()),
                page_count: Some(32),
                barcode: Some("001234567890".to_owned()),
                variants: vec![9002, 9003],
                reprints: vec![9100],
            }
        );

        let sparse: MetronIssueFactsResponse = serde_json::from_str(
            r#"{"metron_issue_id": 9001, "price": null, "page_count": null,
                "barcode": null, "variants": [], "reprints": []}"#,
        )
        .unwrap();
        assert_eq!(sparse.price, None);
        assert_eq!(sparse.variants, Vec::<i64>::new());
        assert_eq!(MAX_RELATED_IDS, 100);
    }
}
