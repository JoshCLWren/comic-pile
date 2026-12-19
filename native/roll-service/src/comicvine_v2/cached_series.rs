use super::*;

/// A series import needs a complete roster. Never infer completeness from a
/// reader's collection, or use private titles as provider metadata.
pub(super) async fn roster(state: &AppState, volume: i32) -> Result<Option<(Value, Vec<Value>)>, ApiError> {
    let conn = db::checkout(state).await?;
    let rows = conn.query(
        "SELECT v.metadata_json, e.external_id, e.metadata_json
         FROM global_comicvine_series_mappings s
         JOIN external_identities v ON v.id=s.external_identity_id
         JOIN global_comicvine_issue_mappings g ON g.series_mapping_id=s.id
         JOIN external_identities e ON e.id=g.external_identity_id
         WHERE s.status='confirmed' AND g.status='confirmed' AND v.external_id=$1
           AND v.provider='comicvine' AND v.entity_type='series'
           AND e.provider='comicvine' AND e.entity_type='issue'
           AND coalesce(nullif(g.volume_key,''),v.external_id)=v.external_id
           AND coalesce(e.metadata_json #>> '{volume,id}',v.external_id)=v.external_id
         ORDER BY e.metadata_json->>'cover_date', length(e.external_id), e.external_id",
        &[&volume.to_string()],
    ).await.map_err(db::query_error)?;
    let Some(first) = rows.first() else {return Ok(None)};
    let series: Value = first.get(0);
    if series["name"].as_str().is_none_or(|name| name.trim().is_empty()) || series["count_of_issues"].as_u64() != Some(rows.len() as u64) {
        return Ok(None);
    }
    let mut roster = Vec::with_capacity(rows.len());
    for row in rows {
        let Ok(id) = row.get::<_,String>(1).parse::<i32>() else {return Ok(None)};
        let mut metadata: Value = row.get(2);
        if metadata["issue_number"].is_null() {return Ok(None)}
        metadata["id"] = Value::from(id);
        roster.push(metadata);
    }
    Ok(Some((serde_json::json!({"results":series}),roster)))
}
