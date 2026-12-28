//! Owner-scoped Metron publishing facts for one exact comic (#7808).
//!
//! Facts live in typed Metron sidecar tables written by the bounded backfill
//! (#7806, #7807). This reader serves only facts for an issue the token's owner
//! holds, with one folded authentication statement and bounded related-id
//! arrays so opening a comic stays inside the per-action database budget
//! (#7616). A missing or failing Metron record simply yields `null`.

#![forbid(unsafe_code)]

use crate::{
    auth::{validate_folded_auth, FoldedAuthRow, VerifiedAccessClaims, FOLDED_AUTH_CTES},
    db, ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

/// Cap related Metron issue ids per list so one response can never grow
/// without bound (#7616).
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

#[derive(Debug, Deserialize)]
struct FactsPayload {
    auth: Option<FoldedAuthRow>,
    owned: bool,
    facts: Option<MetronIssueFactsResponse>,
}

/// One statement: folded authentication, owner scope, Metron facts and bounded
/// variant/reprint ids. The `LIMIT $5` keeps each array bounded on the server.
fn facts_statement() -> &'static str {
    static SQL: OnceLock<String> = OnceLock::new();
    SQL.get_or_init(|| {
        format!(
            "WITH {FOLDED_AUTH_CTES},
owned AS (
  SELECT i.id FROM issues i JOIN threads t ON t.id=i.thread_id
  JOIN me ON me.user_id=t.user_id WHERE i.id=$4 LIMIT 1
),
identity AS (
  SELECT m.external_identity_id
  FROM issue_external_identity_mappings m
  JOIN owned ON owned.id=m.issue_id
  WHERE m.status='confirmed'
  ORDER BY m.confidence DESC NULLS LAST, m.external_identity_id
  LIMIT 1
)
SELECT jsonb_build_object(
  'auth', (SELECT jsonb_build_object('password_epoch', password_epoch, 'revoked', revoked) FROM auth),
  'owned', EXISTS(SELECT 1 FROM owned),
  'facts', (
    SELECT jsonb_build_object(
      'metron_issue_id', f.metron_issue_key,
      'price', f.price::text,
      'page_count', f.page_count,
      'barcode', COALESCE(NULLIF(btrim(f.upc), ''), NULLIF(btrim(f.sku), '')),
      'variants', COALESCE((
        SELECT array_agg(v.variant_metron_issue_id ORDER BY v.variant_metron_issue_id)
        FROM (SELECT variant_metron_issue_id FROM metron_issue_variants
              WHERE external_identity_id = f.external_identity_id
              ORDER BY variant_metron_issue_id LIMIT $5) v
      ), ARRAY[]::bigint[]),
      'reprints', COALESCE((
        SELECT array_agg(r.reprint_metron_issue_id ORDER BY r.reprint_metron_issue_id)
        FROM (SELECT reprint_metron_issue_id FROM metron_issue_reprints
              WHERE external_identity_id = f.external_identity_id
              ORDER BY reprint_metron_issue_id LIMIT $5) r
      ), ARRAY[]::bigint[])
    )
    FROM metron_issue_facts f
    JOIN identity ON identity.external_identity_id = f.external_identity_id
    LIMIT 1
  )
)::text"
        )
    })
}

/// Read Metron publishing facts for one owned issue, or `null` when none exist.
#[utoipa::path(
    get,
    path = "/api/v2/issues/{issue_id}/metron",
    operation_id = "issue_metron_facts",
    params(("issue_id" = i32, Path, description = "Owner-scoped ComicPile issue id")),
    tag = "issues",
    responses(
        (status = 200, description = "Stored Metron publishing facts, or null when none are known",
            body = Option<MetronIssueFactsResponse>),
        (status = 401, description = "Invalid or revoked access token"),
        (status = 404, description = "Issue is not owned by the reader")
    ),
    security(("HTTPBearer" = []))
)]
pub async fn issue_metron_facts(
    State(state): State<Arc<AppState>>,
    claims: VerifiedAccessClaims,
    Path(issue_id): Path<i32>,
) -> Result<Json<Option<MetronIssueFactsResponse>>, ApiError> {
    let username = claims.username().to_owned();
    let jti = claims.jti().to_owned();
    let epoch = claims.expected_epoch().unwrap_or(i64::MAX);
    let limit = MAX_RELATED_IDS as i64;
    let connection = db::checkout(&state).await?;
    let row = db::query_one_optional(
        &state,
        connection,
        facts_statement(),
        &[&username, &jti, &epoch, &issue_id, &limit],
    )
    .await?
    .ok_or_else(|| ApiError::Internal("Internal Server Error".into()))?;
    let payload: String = row.try_get(0).map_err(db::query_error)?;
    let payload: FactsPayload = serde_json::from_str(&payload).map_err(|e| {
        tracing::debug!(
            error_kind = crate::error_kind(&e),
            "preserved underlying error before mapping"
        );
        ApiError::Internal("Invalid stored facts".into())
    })?;
    validate_folded_auth(&claims, payload.auth.as_ref())?;
    if !payload.owned {
        return Err(ApiError::NotFound("Issue not found".into()));
    }
    Ok(Json(payload.facts))
}

/// Serve and publish the Metron facts route from one declaration (#6761).
pub(crate) fn contract_routes() -> utoipa_axum::router::OpenApiRouter<Arc<AppState>> {
    utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(issue_metron_facts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_folds_auth_and_bounds_related_arrays() {
        let sql = facts_statement();
        assert!(sql.contains(&FOLDED_AUTH_CTES));
        assert!(sql.contains("LIMIT $5"));
        assert!(sql.contains("metron_issue_facts"));
        assert!(sql.contains("metron_issue_variants"));
        assert!(sql.contains("metron_issue_reprints"));
        assert!(sql.contains("JOIN me ON me.user_id=t.user_id WHERE i.id=$4"));
        assert_eq!(MAX_RELATED_IDS, 100);
    }

    #[test]
    fn payload_decodes_nullable_facts_and_leading_zero_barcode() {
        let payload: FactsPayload = serde_json::from_str(
            r#"{
                "auth": {"password_epoch": 0, "revoked": false},
                "owned": true,
                "facts": {
                    "metron_issue_id": 9001,
                    "price": "3.99",
                    "page_count": 32,
                    "barcode": "001234567890",
                    "variants": [9002, 9003],
                    "reprints": [9100]
                }
            }"#,
        )
        .unwrap();
        assert_eq!(
            payload.facts,
            Some(MetronIssueFactsResponse {
                metron_issue_id: 9001,
                price: Some("3.99".to_owned()),
                page_count: Some(32),
                barcode: Some("001234567890".to_owned()),
                variants: vec![9002, 9003],
                reprints: vec![9100],
            })
        );

        let empty: FactsPayload = serde_json::from_str(
            r#"{"auth": {"password_epoch": 0, "revoked": false}, "owned": true, "facts": null}"#,
        )
        .unwrap();
        assert_eq!(empty.facts, None);
    }
}
