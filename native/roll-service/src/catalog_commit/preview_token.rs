//! Preview tokens, request fingerprints, and receipt replay for the
//! series-mapping commit. Split out of `catalog_commit.rs` (#7428).

use super::*;

pub(super) fn conflict(code: &str) -> ApiError {
    ApiError::Conflict(code.to_string())
}
pub(super) fn unprocessable(code: &str) -> ApiError {
    // 422 Unprocessable Entity matches Python's HTTP_422_UNPROCESSABLE_CONTENT
    ApiError::Unprocessable(code.to_string())
}
pub(super) fn unauthorized(code: &str) -> ApiError {
    ApiError::Unauthorized(code.to_string())
}

pub(crate) fn now_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Python-compatible HMAC-SHA256 over json.dumps(payload, sort_keys=True).
/// Python's default separators are (', ', ': ').
pub(super) fn _verify_signature(secret: &str, payload: &Value, signature: &str) -> bool {
    let canonical = canonical_json(payload);
    let Ok(expected) = hmac_sha256_hex(secret, &canonical) else {
        return false;
    };
    constant_time_eq(expected.as_bytes(), signature.as_bytes())
}

pub(super) fn hex_digest(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hmac_sha256_hex(secret: &str, message: &str) -> Result<String, ApiError> {
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|_| ApiError::Internal("signature unavailable".to_string()))?;
    mac.update(message.as_bytes());
    Ok(hex_digest(&mac.finalize().into_bytes()))
}

pub(super) fn sha256_hex(message: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(message.as_bytes());
    hex_digest(&hasher.finalize())
}

pub(super) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Canonical JSON matching Python json.dumps(obj, sort_keys=True) default separators.
/// Python defaults: separators=(', ', ': '), ensure_ascii=True.
pub(super) fn python_json_string(value: &str) -> String {
    let encoded = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string());
    let mut ascii = String::with_capacity(encoded.len());
    for ch in encoded.chars() {
        if ch.is_ascii() {
            ascii.push(ch);
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]).iter() {
                ascii.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    ascii
}

pub(crate) fn canonical_json(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => python_json_string(s),
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(canonical_json).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let items: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}: {}", python_json_string(k), canonical_json(&m[k])))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

pub(super) fn verify_preview_token(
    secret: &str,
    token: &str,
    expected_user_id: i32,
) -> Result<Value, ApiError> {
    let token_data: Value =
        serde_json::from_str(token).map_err(|_| unauthorized("invalid_preview_token"))?;
    let payload = token_data
        .get("payload")
        .cloned()
        .ok_or_else(|| unauthorized("invalid_preview_token"))?;
    let signature = token_data
        .get("signature")
        .and_then(|s| s.as_str())
        .ok_or_else(|| unauthorized("invalid_preview_token"))?;
    if !payload.is_object() {
        return Err(unauthorized("invalid_preview_token"));
    }
    let payload_json = canonical_json(&payload);
    let expected_sig = hmac_sha256_hex(secret, &payload_json)?;
    if !constant_time_eq(expected_sig.as_bytes(), signature.as_bytes()) {
        return Err(unauthorized("invalid_preview_token"));
    }
    let expires_at = payload
        .get("expires_at")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if expires_at < now_f64() {
        return Err(conflict(ERROR_PREVIEW_EXPIRED));
    }
    let uid = payload
        .get("user_id")
        .and_then(|v| v.as_i64())
        .unwrap_or(-1);
    if uid != i64::from(expected_user_id) {
        return Err(unauthorized("invalid_preview_token"));
    }
    Ok(payload)
}

pub(super) fn canonical_row_ids(approved_row_ids: &[String]) -> Vec<String> {
    let set: std::collections::BTreeSet<String> = approved_row_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    set.into_iter().collect()
}

pub(super) fn request_fingerprint(preview_token: &str, canonical_rows: &[String]) -> String {
    // Python: json.dumps({"preview_token":..., "approved_row_ids":...}, sort_keys=True, separators=(",", ":"))
    // sort_keys=True and separators=(",",":") - with keys sorted, approved_row_ids comes before preview_token
    let s = format!(
        "{{\"approved_row_ids\":{},\"preview_token\":{}}}",
        serde_json::to_string(canonical_rows).unwrap_or_default(),
        serde_json::to_string(preview_token).unwrap_or_default()
    );
    sha256_hex(&s)
}

/// Rebuild the committed response from the typed receipt rows (#7648). The
/// JSON column is still dual-written but is no longer read here: rows and
/// lists reproduce exactly what the stored response held, including order.
pub(super) async fn replay_receipt(
    conn: &tokio_postgres::Client,
    user_id: i32,
    idempotency_key: &str,
    fingerprint: &str,
) -> Result<Option<CommitResponse>, ApiError> {
    use super::cover_persist::CoverOutcomeStatus;

    let row = conn
        .query_opt(
            "SELECT id, request_fingerprint, idempotency_key FROM catalog_commit_receipts
             WHERE user_id = $1 AND idempotency_key = $2",
            &[&user_id, &idempotency_key],
        )
        .await
        .map_err(db::query_error)?;
    let Some(row) = row else { return Ok(None) };
    let receipt_id: i32 = row.try_get(0).map_err(db::query_error)?;
    let stored_fp: String = row.try_get(1).map_err(db::query_error)?;
    if stored_fp != fingerprint {
        return Err(conflict(ERROR_IDEMPOTENCY_CONFLICT));
    }
    let response_key: String = row.try_get(2).map_err(db::query_error)?;

    let series = conn
        .query_opt(
            "SELECT e.provider, e.external_id, s.status, s.evidence_source
             FROM catalog_commit_receipt_series s
             JOIN external_identities e ON e.id = s.external_identity_id
             WHERE s.receipt_id = $1",
            &[&receipt_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(series) = series else {
        return Err(conflict(ERROR_IDEMPOTENCY_CONFLICT));
    };

    let mut confirmed_issue_ids = Vec::new();
    let mut already_confirmed_issue_ids = Vec::new();
    let mut needs_review_issue_ids = Vec::new();
    let mut hydration_queued_issue_ids = Vec::new();
    for issue in conn
        .query(
            "SELECT outcome, issue_id FROM catalog_commit_receipt_issues
             WHERE receipt_id = $1 ORDER BY outcome, position",
            &[&receipt_id],
        )
        .await
        .map_err(db::query_error)?
    {
        let outcome: String = issue.try_get(0).map_err(db::query_error)?;
        let issue_id: i32 = issue.try_get(1).map_err(db::query_error)?;
        match outcome.as_str() {
            "confirmed" => confirmed_issue_ids.push(issue_id),
            "already_confirmed" => already_confirmed_issue_ids.push(issue_id),
            "needs_review" => needs_review_issue_ids.push(issue_id),
            "hydration_queued" => hydration_queued_issue_ids.push(issue_id),
            _ => {
                return Err(ApiError::Internal(
                    "unknown catalog receipt issue outcome".to_string(),
                ))
            }
        }
    }

    let mut cover_outcomes = Vec::new();
    for cover in conn
        .query(
            "SELECT row_id, issue_id, thread_id, status, reason_code
             FROM catalog_commit_receipt_covers
             WHERE receipt_id = $1 ORDER BY position",
            &[&receipt_id],
        )
        .await
        .map_err(db::query_error)?
    {
        let status_text: String = cover.try_get(3).map_err(db::query_error)?;
        let status: CoverOutcomeStatus = serde_json::from_value(Value::String(status_text))
            .map_err(|_| ApiError::Internal("unknown catalog receipt cover status".to_string()))?;
        cover_outcomes.push(CoverOutcome {
            row_id: cover.try_get(0).map_err(db::query_error)?,
            issue_id: cover.try_get(1).map_err(db::query_error)?,
            thread_id: cover.try_get(2).map_err(db::query_error)?,
            status,
            reason_code: cover.try_get(4).map_err(db::query_error)?,
        });
    }

    let mut refused_rows = Vec::new();
    for refused in conn
        .query(
            "SELECT row_id, issue_id, thread_id, reason_code, correlation_id
             FROM catalog_commit_receipt_refused_rows
             WHERE receipt_id = $1 ORDER BY position",
            &[&receipt_id],
        )
        .await
        .map_err(db::query_error)?
    {
        refused_rows.push(RefusedRow {
            row_id: refused.try_get(0).map_err(db::query_error)?,
            issue_id: refused.try_get(1).map_err(db::query_error)?,
            thread_id: refused.try_get(2).map_err(db::query_error)?,
            reason_code: refused.try_get(3).map_err(db::query_error)?,
            correlation_id: refused.try_get(4).map_err(db::query_error)?,
        });
    }

    Ok(Some(CommitResponse {
        idempotency_key: response_key,
        confirmed_issue_ids,
        already_confirmed_issue_ids,
        needs_review_issue_ids,
        hydration_queued_issue_ids,
        series_mapping: CommitSeriesMapping {
            provider: series.try_get(0).map_err(db::query_error)?,
            external_id: series.try_get(1).map_err(db::query_error)?,
            status: series.try_get(2).map_err(db::query_error)?,
            evidence_source: series.try_get(3).map_err(db::query_error)?,
        },
        refused_rows,
        cover_outcomes,
    }))
}
