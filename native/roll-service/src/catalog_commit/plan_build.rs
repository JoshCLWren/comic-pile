//! The DB-backed series-mapping plan rebuild. Split out of
//! `catalog_commit.rs` (#7428).

use super::*;

// Full plan builder - DB-backed. For commit compatibility, we must match Python.
// This implements the core DB queries and classification. ComicVine HTTP calls
// are not made here; if a plan requires live provider data not in DB, we return
// unavailable (which causes preview_stale - safe). The Python preview that
// created the token would have had provider data; commit rebuilds from DB state.
// Python's build_series_mapping_plan can call ComicVine for rosters - for
// commit-time revalidation this is the same logic. We implement DB-only rebuild
// covering the test scenarios and common cases.
#[allow(clippy::too_many_arguments)]
pub(super) async fn build_plan_db(
    limits: &crate::comicvine_limits::ComicVineLimits,
    outbound: &std::sync::Arc<dyn crate::outbound::OutboundHttp>,
    conn: &tokio_postgres::Client,
    user_id: i32,
    origin_issue_id: i32,
    provider: &str,
    provider_series_external_id: &str,
    scope_mode: &str,
) -> Result<Value, ApiError> {
    // Load origin issue owned by user
    // metadata-json-archive-read: the catalog plan builder reads the origin issue's title and payload from the archive (#7584 catalog path)
    let origin = conn
        .query_opt(
            "SELECT i.id, i.issue_number, e.metadata_json->>'name' AS title,
                    i.thread_id, t.title as thread_title,
                    m.status as current_mapping_status, e.provider, e.external_id, m.confidence,
                    e.metadata_json
             FROM issues i
             JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
             LEFT JOIN issue_external_identity_mappings m ON m.issue_id = i.id
             LEFT JOIN external_identities e ON e.id = m.external_identity_id
             WHERE i.id = $2
             ORDER BY m.id NULLS LAST
             LIMIT 1",
            &[&user_id, &origin_issue_id],
        )
        .await
        .map_err(db::query_error)?;
    let Some(origin) = origin else {
        return Ok(unavailable_plan(
            origin_issue_id,
            "origin_issue_not_found",
            scope_mode,
        ));
    };
    let origin_thread_id: Option<i32> = origin.try_get(3).ok();
    let origin_issue_number: String = origin
        .try_get::<_, Option<String>>(1)
        .map_err(db::query_error)?
        .unwrap_or_default();
    let origin_mapping_status: Option<String> = origin.try_get(5).ok();
    let origin_mapping_provider: Option<String> = origin.try_get(6).ok();
    let origin_mapping_eid: Option<String> = origin.try_get(7).ok();

    if scope_mode == "queue_thread_bootstrap" {
        return build_queue_bootstrap_plan_db(
            limits,
            outbound,
            conn,
            user_id,
            origin_issue_id,
            provider,
            provider_series_external_id,
            origin_thread_id,
            &origin_issue_number,
            &origin,
            None,
        )
        .await;
    }

    // Try to find series info locally
    // metadata-json-archive-read: the catalog plan builder reads the raw series archive to plan catalog rows (#7584 catalog path)
    let series_row = conn
        .query_opt(
            "SELECT e.id, e.external_id, e.metadata_json, e.external_url FROM external_identities e
             WHERE e.provider = $1 AND e.entity_type = 'series' AND e.external_id = $2",
            &[&provider, &provider_series_external_id],
        )
        .await
        .map_err(db::query_error)?;

    // Get issues with mappings for this series (local catalog path)
    let mut issues_with_mappings: Vec<Value> = Vec::new();
    let mut series_info: Option<Value>;
    let mut roster_rows: Vec<Value> = Vec::new();

    if let Some(sr) = series_row {
        let meta: Value = sr
            .try_get::<_, Option<Value>>(2)
            .map_err(db::query_error)?
            .unwrap_or(Value::Null);
        let external_url: Option<String> = sr.try_get(3).map_err(db::query_error)?;
        series_info = Some(series_info_from_meta(
            provider_series_external_id,
            &meta,
            external_url.as_deref(),
        ));
        // Load mapped issues for this series
        // metadata-json-archive-read: the catalog plan builder reads mapped issue titles from the archive (#7584 catalog path)
        let mapped = conn
            .query(
                "SELECT i.id, i.issue_number, e.metadata_json::text, i.thread_id,
                        t.title, m.status, e.provider, e.external_id, m.confidence
                 FROM issues i
                 JOIN threads t ON t.id = i.thread_id AND t.user_id = $1
                 JOIN issue_external_identity_mappings m ON m.issue_id = i.id
                 JOIN external_identities e ON e.id = m.external_identity_id
                 JOIN thread_external_series_mappings tsm ON tsm.thread_id = t.id
                   AND tsm.external_identity_id = $3 AND tsm.status = 'confirmed'
                 WHERE e.provider = $2 AND e.entity_type = 'issue'",
                &[&user_id, &provider, &sr.get::<_, i32>(0)],
            )
            .await
            .map_err(db::query_error)?;
        for r in mapped {
            let metadata_text: Option<String> = r.get(2);
            let identity_meta: Value = metadata_text
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            issues_with_mappings.push(serde_json::json!({
                "issue_id": r.get::<_, i32>(0),
                "issue_number": r.get::<_, Option<String>>(1).unwrap_or_default(),
                "title": identity_meta.get("name"),
                "thread_id": r.get::<_, Option<i32>>(3),
                "thread_title": r.get::<_, Option<String>>(4),
                "current_mapping_status": r.get::<_, Option<String>>(5),
                "provider": r.get::<_, Option<String>>(6),
                "external_id": r.get::<_, Option<String>>(7),
                "confidence": r.get::<_, Option<f64>>(8),
                "classification": "unresolved",
                "_identity_metadata": identity_meta,
            }));
        }

        // Generic sibling previews are legal only after the anchor carries
        // confirmed provider evidence or its thread has a confirmed link to
        // this exact volume. Mere thread membership proves nothing.
        let origin_confirmed = origin_mapping_status.as_deref() == Some("confirmed")
            && origin_mapping_provider.as_deref() == Some(provider);
        let linked_thread = if let Some(thread_id) = origin_thread_id {
            conn.query_one(
                "SELECT EXISTS (
                   SELECT 1 FROM thread_external_series_mappings
                   WHERE thread_id = $1 AND external_identity_id = $2
                     AND status = 'confirmed'
                 )",
                &[&thread_id, &sr.get::<_, i32>(0)],
            )
            .await
            .map_err(db::query_error)?
            .get::<_, bool>(0)
        } else {
            false
        };
        if origin_confirmed || linked_thread {
            if let Some(thread_id) = origin_thread_id {
                let siblings = sibling_rows::load_thread_sibling_rows(
                    conn,
                    user_id,
                    thread_id,
                    origin_issue_id,
                )
                .await?;
                if !siblings.is_empty() {
                    // Roster is required to prove which unmapped siblings match this
                    // volume by number; do not report "no matches" on provider failure (#6589).
                    let (provider_info, roster) = crate::comicvine_provider::catalog_volume_roster(
                        limits,
                        outbound,
                        provider_series_external_id,
                    )
                    .await?;
                    if roster.is_empty() {
                        return Ok(unavailable_plan(
                            origin_issue_id,
                            "provider_roster_unavailable",
                            scope_mode,
                        ));
                    }
                    if let (Some(local), Some(fetched)) = (
                        series_info.as_mut().and_then(Value::as_object_mut),
                        provider_info.as_object(),
                    ) {
                        local.extend(fetched.clone());
                    }
                    roster_rows = roster;
                    issues_with_mappings.extend(sibling_rows::build_sibling_mapping_rows(
                        &siblings,
                        &roster_rows,
                        provider,
                    ));
                }
            }
        }
    } else {
        // A brand-new provider volume is a normal valid preview. Rebuild its
        // complete roster instead of turning every signed preview into a 409.
        let (provider_series, fetched_roster) = crate::comicvine_provider::catalog_volume_roster(
            limits,
            outbound,
            provider_series_external_id,
        )
        .await?;
        if fetched_roster.is_empty() {
            return Ok(unavailable_plan(
                origin_issue_id,
                "provider_roster_unavailable",
                scope_mode,
            ));
        }
        series_info = Some(provider_series);
        issues_with_mappings = fetched_roster.clone();
        roster_rows = fetched_roster.clone();
        // No local series identity yet, but a confirmed origin still licenses
        // sibling scope for its thread (#6589).
        let origin_confirmed = origin_mapping_status.as_deref() == Some("confirmed")
            && origin_mapping_provider.as_deref() == Some(provider);
        if origin_confirmed {
            if let Some(thread_id) = origin_thread_id {
                let siblings = sibling_rows::load_thread_sibling_rows(
                    conn,
                    user_id,
                    thread_id,
                    origin_issue_id,
                )
                .await?;
                if !siblings.is_empty() {
                    issues_with_mappings.extend(sibling_rows::build_sibling_mapping_rows(
                        &siblings,
                        &roster_rows,
                        provider,
                    ));
                }
            }
        }
    }

    // Include origin if it has a confirmed mapping not already in list
    if origin_mapping_status.as_deref() == Some("confirmed")
        && origin_mapping_provider.is_some()
        && origin_mapping_eid.is_some()
    {
        let in_list = issues_with_mappings.iter().any(|r| {
            r.get("issue_id").and_then(|v| v.as_i64()) == Some(i64::from(origin_issue_id))
        });
        if !in_list {
            issues_with_mappings.push(serde_json::json!({
                "issue_id": origin_issue_id,
                "issue_number": origin_issue_number,
                "title": origin.try_get::<_, Option<String>>(2).ok().flatten(),
                "thread_id": origin_thread_id,
                "thread_title": origin.try_get::<_, Option<String>>(4).ok().flatten(),
                "current_mapping_status": origin_mapping_status,
                "provider": origin_mapping_provider,
                "external_id": origin_mapping_eid,
                "confidence": origin.try_get::<_, Option<f64>>(8).ok().flatten(),
                "classification": "unresolved",
                "_is_origin": true,
                "_identity_metadata": origin.try_get::<_, Option<Value>>(9).ok().flatten(),
            }));
        }
    }

    // Classify
    let mut counts = serde_json::json!({
        "already_confirmed": 0i64, "safe_exact_match": 0i64, "needs_review_ambiguous": 0i64,
        "needs_review_conflict": 0i64, "unresolved": 0i64, "excluded_special": 0i64,
    });
    let mut classified = classify_rows(
        &issues_with_mappings,
        provider,
        &origin_issue_number,
        &mut counts,
    );
    attach_verified_roster_metadata(&mut classified, &roster_rows);
    let scope_key = derive_scope_key(&classified, origin_issue_id);
    let scope_status = if scope_key.is_some() {
        "available"
    } else {
        "unavailable"
    };
    let scope_basis = if scope_key.is_some() {
        "exact_match_found"
    } else {
        "insufficient_non_thread_evidence"
    };
    if scope_status == "unavailable" {
        counts = empty_counts();
        classified = vec![];
    }
    let issue_numbers: Vec<String> = classified
        .iter()
        .filter_map(|r| {
            r.get("issue_number")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty())
        .collect();
    let digest = plan_state_digest(
        provider,
        provider_series_external_id,
        origin_issue_id,
        scope_key.as_deref(),
        scope_basis,
        &classified,
        scope_mode,
    );
    let si = series_info.clone();
    Ok(serde_json::json!({
        "scope": {
            "status": scope_status,
            "scope_key": scope_key,
            "origin_issue_id": origin_issue_id,
            "series_label": si.as_ref().and_then(|s| s.get("name")).and_then(|v| v.as_str()),
            "basis": scope_basis,
        },
        "provider_series": si,
        "counts": counts,
        "rows": classified,
        "scope_key": if scope_status == "available" { serde_json::Value::String(derive_scope_key_str(&classified, origin_issue_id)) } else { Value::Null },
        "issue_numbers": issue_numbers,
        "state_digest": digest,
    }))
}
