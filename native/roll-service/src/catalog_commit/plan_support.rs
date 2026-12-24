//! Plan helpers for commit-time revalidation: approved-row resolution,
//! ownership checks, and the plan state digest. Split out of
//! `catalog_commit.rs` (#7428).

use super::*;

pub(crate) fn inline_hydration_budget(elapsed: Duration) -> Duration {
    // 10s browser deadline minus 1.5s routing/response reserve; hydration
    // must not consume more than 3s or the remainder of that request.
    Duration::from_secs_f64((8.5_f64 - elapsed.as_secs_f64()).clamp(0.0, 3.0))
}

/// Budget for an explicit `metadata:refresh` (#8021): fetching is that
/// route's whole job, so it may use the full request window the inline
/// save path caps at 3s. Still inside the 10s deadline minus the same
/// 1.5s routing/response reserve.
pub(crate) fn explicit_refresh_budget(elapsed: Duration) -> Duration {
    Duration::from_secs_f64((8.5_f64 - elapsed.as_secs_f64()).clamp(0.0, 8.5))
}

pub(super) fn plan_scope_status(plan: &Value) -> &str {
    plan.get("scope")
        .and_then(|s| s.get("status"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

pub(super) fn plan_rows_vec(plan: &Value) -> Vec<Value> {
    plan.get("rows")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
}

pub(super) fn resolve_approved_row(
    row_id: &str,
    rows_by_id: &HashMap<String, Value>,
) -> Result<Value, ApiError> {
    let row = rows_by_id
        .get(row_id)
        .ok_or_else(|| unprocessable(ERROR_INVALID_APPROVED_ROW))?;
    let classification = row
        .get("classification")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ok = classification == BULK_SAFE_CLASSIFICATION
        || (classification == "already_confirmed"
            && row
                .get("metadata_refresh_required")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            && row
                .get("_roster_verified")
                .and_then(|v| v.as_bool())
                .unwrap_or(false));
    if !ok {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    let issue_id = row.get("issue_id").and_then(|v| v.as_i64());
    let provider = row.get("provider").and_then(|v| v.as_str());
    let external_id = row.get("external_id").and_then(|v| v.as_str());
    if issue_id.is_none() || provider.is_none() || external_id.is_none() {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    if external_id.unwrap_or("").trim().is_empty() {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    if row.get("thread_id").and_then(|v| v.as_i64()).is_none() {
        return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
    }
    Ok(row.clone())
}

pub(super) async fn assert_issues_owned(
    conn: &tokio_postgres::Client,
    user_id: i32,
    approved_rows: &[Value],
) -> Result<(), ApiError> {
    let issue_ids: Vec<i32> = approved_rows
        .iter()
        .filter_map(|r| {
            r.get("issue_id")
                .and_then(|v| v.as_i64())
                .and_then(|v| i32::try_from(v).ok())
        })
        .collect();
    if issue_ids.is_empty() {
        return Ok(());
    }
    let rows = conn
        .query(
            "SELECT i.id FROM issues i JOIN threads t ON t.id = i.thread_id
             WHERE i.id = ANY($1) AND t.user_id = $2",
            &[&issue_ids, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let owned: HashSet<i32> = rows.iter().map(|r| r.get::<_, i32>(0)).collect();
    for id in &issue_ids {
        if !owned.contains(id) {
            return Err(unprocessable(ERROR_INVALID_APPROVED_ROW));
        }
    }
    Ok(())
}

// Plan building - compatibility layer. This must produce the same state_digest
// as Python for the same DB state. A full port is large; we implement the
// DB-backed core and compute the digest in the same format.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn build_plan_for_commit(
    limits: &crate::comicvine_limits::ComicVineLimits,
    outbound: &std::sync::Arc<dyn crate::outbound::OutboundHttp>,
    conn: &tokio_postgres::Client,
    user_id: i32,
    origin_issue_id: i32,
    provider: &str,
    provider_series_external_id: &str,
    scope_mode: &str,
) -> Result<Value, ApiError> {
    // For the commit path, we rebuild from DB state to compute state_digest.
    // This is a focused implementation covering the confirmed_origin/queue_thread_bootstrap
    // flows as exercised by existing tests. It queries the same tables Python queries.
    // The digest format must match _plan_state_digest exactly.
    build_plan_db(
        limits,
        outbound,
        conn,
        user_id,
        origin_issue_id,
        provider,
        provider_series_external_id,
        scope_mode,
    )
    .await
}

pub(super) fn plan_state_digest(
    provider: &str,
    provider_series_external_id: &str,
    origin_issue_id: i32,
    scope_key: Option<&str>,
    scope_basis: &str,
    rows: &[Value],
    scope_mode: &str,
) -> String {
    let mut parts = vec![
        format!("mode={scope_mode}"),
        format!("provider={provider}"),
        format!("series={provider_series_external_id}"),
        format!("origin={origin_issue_id}"),
        format!("scope={}", scope_key.unwrap_or("")),
        format!("basis={scope_basis}"),
    ];
    for row in rows {
        // Python binds the digest to `_preview_row_id(issue_id)` — always the
        // `issue:` prefix, never the `roster:` inventory prefix — so recompute
        // it here instead of trusting the row's display row_id.
        let row_id = match row.get("issue_id") {
            Some(Value::Null) | None => "issue:None".to_string(),
            Some(v) => match v.as_i64() {
                Some(id) => format!("issue:{id}"),
                None => format!("issue:{}", v.as_str().unwrap_or("None")),
            },
        };
        let issue_number = row
            .get("issue_number")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let classification = row
            .get("classification")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let current_mapping_status = match row.get("current_mapping_status") {
            Some(Value::Null) | None => String::new(),
            Some(v) => v.as_str().map(|s| s.to_string()).unwrap_or_else(|| {
                if v.is_null() {
                    String::new()
                } else {
                    v.to_string().trim_matches('"').to_string()
                }
            }),
        };
        let rprovider = row.get("provider").and_then(|v| v.as_str()).unwrap_or("");
        let external_id = row
            .get("external_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let thread_id = match row.get("thread_id") {
            Some(Value::Null) | None => String::new(),
            Some(v) => {
                if let Some(i) = v.as_i64() {
                    i.to_string()
                } else if let Some(s) = v.as_str() {
                    s.to_string()
                } else {
                    String::new()
                }
            }
        };
        let meta_refresh = row
            .get("metadata_refresh_required")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let meta_str = if meta_refresh { "True" } else { "False" }; // Python bool str
        parts.push(format!("{row_id}|{issue_number}|{classification}|{current_mapping_status}|{rprovider}|{external_id}|{thread_id}|{meta_str}"));
    }
    sha256_hex(&parts.join("\n"))
}

pub(super) fn empty_counts() -> Value {
    serde_json::json!({
        "already_confirmed": 0,
        "safe_exact_match": 0,
        "needs_review_ambiguous": 0,
        "needs_review_conflict": 0,
        "unresolved": 0,
        "excluded_special": 0,
    })
}

pub(super) fn unavailable_plan(origin_issue_id: i32, basis: &str, scope_mode: &str) -> Value {
    let digest = plan_state_digest("", "", origin_issue_id, None, basis, &[], scope_mode);
    serde_json::json!({
        "scope": {
            "status": "unavailable",
            "scope_key": null,
            "origin_issue_id": origin_issue_id,
            "series_label": null,
            "basis": basis,
        },
        "provider_series": null,
        "counts": empty_counts(),
        "rows": [],
        "scope_key": null,
        "issue_numbers": [],
        "state_digest": digest,
    })
}
