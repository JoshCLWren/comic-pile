//! The queue-thread bootstrap plan and its row classification. Split out
//! of `catalog_commit.rs` (#7428).

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn build_queue_bootstrap_plan_db(
    limits: &crate::comicvine_limits::ComicVineLimits,
    outbound: &std::sync::Arc<dyn crate::outbound::OutboundHttp>,
    conn: &tokio_postgres::Client,
    user_id: i32,
    origin_issue_id: i32,
    provider: &str,
    provider_series_external_id: &str,
    origin_thread_id: Option<i32>,
    _origin_issue_number: &str,
    origin: &tokio_postgres::Row,
    _series_info: Option<Value>,
) -> Result<Value, ApiError> {
    let Some(thread_id) = origin_thread_id else {
        return Ok(unavailable_plan(
            origin_issue_id,
            "origin_issue_without_thread",
            "queue_thread_bootstrap",
        ));
    };
    // The Queue preview relies on an actual, complete provider roster to
    // prove cardinality. Do not replace that evidence with local guesses.
    let (series_info, roster) = crate::comicvine_provider::catalog_volume_roster(
        limits,
        outbound,
        provider_series_external_id,
    )
    .await?;
    if roster.is_empty() {
        return Ok(unavailable_plan(
            origin_issue_id,
            "provider_roster_unavailable",
            "queue_thread_bootstrap",
        ));
    }
    let thread_title: String = origin
        .try_get::<_, Option<String>>(4)
        .map_err(db::query_error)?
        .unwrap_or_default();
    let volume_title = series_info
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("");
    // A mismatched title is evidence to explain, not an authorization failure:
    // the reader explicitly selected this volume, so the plan stays reviewable
    // but never pre-selects rows (see `mismatch_evidence`).
    let titles_match = volume_identity_matches(&thread_title, volume_title);
    // metadata-json-archive-read: the queue bootstrap preview reads each mapped issue's archive title (#7584 catalog path)
    let db_rows = conn
        .query(
            "SELECT i.id, i.issue_number, i.thread_id, t.title, m.status,
                e.provider, e.external_id, m.confidence, e.metadata_json::text
         FROM issues i
         JOIN threads t ON t.id = i.thread_id AND t.user_id = $2
         LEFT JOIN issue_external_identity_mappings m ON m.issue_id = i.id
         LEFT JOIN external_identities e ON e.id = m.external_identity_id
         WHERE i.thread_id = $1
         ORDER BY i.position, i.id",
            &[&thread_id, &user_id],
        )
        .await
        .map_err(db::query_error)?;
    let local: Vec<Value> = db_rows
        .iter()
        .map(|r| {
            let meta_string: Option<String> = r.get(8);
            let meta: Value = meta_string
                .as_deref()
                .and_then(|raw| serde_json::from_str(raw).ok())
                .unwrap_or(Value::Null);
            serde_json::json!({
                "issue_id": r.get::<_, i32>(0),
                "issue_number": r.get::<_, Option<String>>(1),
                "title": meta.get("name"),
                "thread_id": r.get::<_, Option<i32>>(2),
                "thread_title": r.get::<_, Option<String>>(3),
                "current_mapping_status": r.get::<_, Option<String>>(4),
                "provider": r.get::<_, Option<String>>(5),
                "external_id": r.get::<_, Option<String>>(6),
                "confidence": r.get::<_, Option<f64>>(7),
                "_identity_metadata": meta,
            })
        })
        .collect();
    if local.is_empty() {
        return Ok(unavailable_plan(
            origin_issue_id,
            "thread_has_no_issues",
            "queue_thread_bootstrap",
        ));
    }
    let mut counts = empty_counts();
    let mut classified = classify_queue_bootstrap_rows(
        &dedupe_rows_by_issue(&local),
        &roster,
        provider,
        &mut counts,
    );
    attach_verified_roster_metadata(&mut classified, &roster);
    let scope_key = derive_scope_key(&classified, origin_issue_id);
    let basis = bootstrap_basis(titles_match, scope_key.is_some());
    let status = if scope_key.is_some() {
        "available"
    } else {
        "unavailable"
    };
    if scope_key.is_none() {
        counts = empty_counts();
        classified.clear();
    }
    // No silent confirmation: on a title disagreement every verified row needs
    // explicit reader approval before the commit may apply it.
    with_explicit_selection(&mut classified, titles_match);
    let issue_numbers: Vec<String> = classified
        .iter()
        .filter_map(|r| {
            r.get("issue_number")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|s| !s.is_empty())
        .collect();
    let digest = plan_state_digest(
        provider,
        provider_series_external_id,
        origin_issue_id,
        scope_key.as_deref(),
        basis,
        &classified,
        "queue_thread_bootstrap",
    );
    Ok(serde_json::json!({
        "scope": {
            "status": status,
            "scope_key": scope_key,
            "origin_issue_id": origin_issue_id,
            "series_label": series_info.get("name"),
            "basis": basis,
        },
        "provider_series": series_info,
        "counts": counts,
        "rows": classified,
        "scope_key": scope_key,
        "issue_numbers": issue_numbers,
        "state_digest": digest,
    }))
}

pub(super) fn classify_queue_bootstrap_rows(
    local_rows: &[Value],
    roster: &[Value],
    provider: &str,
    counts: &mut Value,
) -> Vec<Value> {
    let roster_labels = roster_labels(roster);
    let local_labels: Vec<NormalizedIssueLabel> = local_rows
        .iter()
        .map(|row| {
            normalized_issue_label(
                row.get("issue_number")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        })
        .collect();
    let local_eligible: Vec<usize> = local_rows
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            let number = row
                .get("issue_number")
                .and_then(Value::as_str)
                .unwrap_or("");
            !is_special_issue(number) && !issue_label_unidentifiable(&local_labels[*index])
        })
        .map(|(index, _)| index)
        .collect();
    let local_eligible_counts = equivalent_label_counts(
        &local_eligible
            .iter()
            .map(|&index| local_labels[index].clone())
            .collect::<Vec<_>>(),
    );
    let mut local_number_counts: HashMap<usize, usize> = HashMap::new();
    for (position, index) in local_eligible.iter().enumerate() {
        local_number_counts.insert(*index, local_eligible_counts[position]);
    }
    let confirmed_external_ids: HashSet<String> = local_rows
        .iter()
        .filter_map(|row| {
            if row.get("current_mapping_status").and_then(Value::as_str) == Some("confirmed") {
                row.get("external_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            } else {
                None
            }
        })
        .collect();
    let mut consumed_ids: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (row_index, info) in local_rows.iter().enumerate() {
        let mut row = info.clone();
        let number = row
            .get("issue_number")
            .and_then(Value::as_str)
            .unwrap_or("");
        let label = &local_labels[row_index];
        let local_row_count = local_number_counts.get(&row_index).copied().unwrap_or(0);
        let matching = matching_label_indices(label, &roster_labels);
        let match_count = matching.len();
        let match_row = matching.first().map(|&index| &roster[index]);
        let mapping_status = row.get("current_mapping_status").and_then(Value::as_str);
        let mapping_provider = row.get("provider").and_then(Value::as_str);
        let classification = if is_special_issue(number) {
            "excluded_special"
        } else if mapping_status == Some("confirmed") && mapping_provider != Some(provider) {
            "needs_review_conflict"
        } else if issue_label_unidentifiable(label) {
            "needs_review_ambiguous"
        } else if mapping_status == Some("confirmed") {
            // A confirmed provider identity is authoritative for this local
            // issue. It either is this volume's own identity (refreshable
            // below) or belongs to another provider volume: a ComicPile
            // thread may legitimately span volumes (#6345), so both are
            // already mapped, never a conflict needing repair. The commit
            // guard still refuses to overwrite it without explicit replace.
            "already_confirmed"
        } else if !issue_label_unidentifiable(label) && local_row_count == 1 && match_count == 1 {
            if let Some(match_row) = match_row {
                if let Some(external_id) = match_row.get("external_id").and_then(Value::as_str) {
                    consumed_ids.insert(external_id.to_owned());
                }
                if let Some(object) = row.as_object_mut() {
                    object.insert("provider".to_owned(), serde_json::json!(provider));
                    object.insert(
                        "external_id".to_owned(),
                        match_row.get("external_id").cloned().unwrap_or(Value::Null),
                    );
                    let old_title = object.get("title").cloned().unwrap_or(Value::Null);
                    object.insert(
                        "title".to_owned(),
                        match_row
                            .get("title")
                            .filter(|t| !t.is_null())
                            .cloned()
                            .unwrap_or(old_title),
                    );
                    object.insert(
                        "confidence".to_owned(),
                        match_row.get("confidence").cloned().unwrap_or(Value::Null),
                    );
                }
            }
            "safe_exact_match"
        } else if !issue_label_unidentifiable(label) && (local_row_count > 1 || match_count > 1) {
            "needs_review_ambiguous"
        } else {
            "unresolved"
        };
        if let Some(c) = counts.get(classification).and_then(Value::as_i64) {
            counts[classification] = serde_json::json!(c + 1);
        }
        let id = row
            .get("issue_id")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if let Some(obj) = row.as_object_mut() {
            obj.insert(
                "row_id".to_owned(),
                serde_json::json!(format!("issue:{id}")),
            );
            obj.insert(
                "classification".to_owned(),
                serde_json::json!(classification),
            );
            obj.insert(
                "proposed_mapping".to_owned(),
                serde_json::json!(matches!(
                    classification,
                    "safe_exact_match" | "already_confirmed"
                )),
            );
            obj.insert(
                "default_selected".to_owned(),
                serde_json::json!(classification == "safe_exact_match"),
            );
        }
        out.push(row);
    }
    for item in roster {
        let eid = item
            .get("external_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if consumed_ids.contains(eid) || confirmed_external_ids.contains(eid) {
            continue;
        }
        let mut row = item.clone();
        if let Some(c) = counts.get("unresolved").and_then(Value::as_i64) {
            counts["unresolved"] = serde_json::json!(c + 1);
        }
        let id = row
            .get("issue_id")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        if let Some(obj) = row.as_object_mut() {
            obj.insert("_roster_only".to_owned(), serde_json::json!(true));
            obj.insert(
                "row_id".to_owned(),
                serde_json::json!(format!("roster:{id}")),
            );
            obj.insert("classification".to_owned(), serde_json::json!("unresolved"));
            obj.insert("proposed_mapping".to_owned(), serde_json::json!(false));
            obj.insert("default_selected".to_owned(), serde_json::json!(false));
        }
        out.push(row);
    }
    out
}
