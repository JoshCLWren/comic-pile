//! Fill gaps on confirmed identities only. No title search, mapping mutation,
//! or database connection held across a ComicVine request.
use super::{cover_from_metadata, cover_id_chunks, cover_patch_from_provider_row, nonempty};
use crate::{auth::BackgroundTasks, comicvine_provider, db, ApiError, AppState};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::Arc, time::Duration};

pub(crate) enum Scope {
    Adoption(i32),
    Queue(Vec<i32>),
}

pub(crate) fn schedule(tasks: BackgroundTasks, state: Arc<AppState>, owner: i32, scope: Scope) {
    if let Some(key) = comicvine_provider::provider_api_key() {
        tasks.spawn(async move {
            match tokio::time::timeout(Duration::from_secs(45), fill(&state, owner, scope, &key))
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(_)) => tracing::warn!("confirmed issue metadata storage unavailable"),
                Err(_) => tracing::warn!("confirmed issue metadata timed out"),
            }
        });
    }
}

async fn fill(state: &AppState, owner: i32, scope: Scope, key: &str) -> Result<(), ApiError> {
    let (list, threads, limit) = match scope {
        Scope::Adoption(id) => (Some(id), vec![], 2000_i64),
        Scope::Queue(ids) => (None, ids, 100_i64),
    };
    let sql = format!(
        "SELECT DISTINCT e.external_id, e.metadata_json::jsonb,
                e.metadata_json::jsonb='{{}}'::jsonb AS empty_identity
         FROM threads t JOIN issues i ON i.thread_id=t.id
         JOIN issue_external_identity_mappings m ON m.issue_id=i.id AND m.status='confirmed'
         JOIN external_identities e ON e.id=m.external_identity_id
         WHERE t.user_id=$1 AND i.merged_into_issue_id IS NULL
           AND (t.id=ANY($2::int[]) OR EXISTS (
             SELECT 1 FROM custom_cbl_entries c JOIN custom_cbl_lists l ON l.id=c.list_id
             WHERE l.user_id=$1 AND l.id=$3 AND c.issue_id=i.id))
           AND e.provider='comicvine' AND e.entity_type='issue' AND e.external_id ~ '^[0-9]+$'
           AND NOT EXISTS (SELECT 1 FROM issue_external_identity_mappings other
               WHERE other.issue_id=i.id AND other.status='confirmed' AND other.id<>m.id)
           AND ({} IS NULL OR COALESCE(e.metadata_json->>'issue_number','')=''
             OR COALESCE(e.metadata_json#>>'{{volume,name}}',e.metadata_json->>'volume_name','')='')
         ORDER BY empty_identity DESC, e.external_id LIMIT $4",
        super::cover_sql("e.metadata_json")
    );
    let rows = db::checkout(state)
        .await?
        .query(&sql, &[&owner, &threads, &list, &limit])
        .await
        .map_err(db::query_error)?;
    let mut ids = Vec::new();
    let mut originals = HashMap::new();
    for row in rows {
        let id: String = row.try_get(0).map_err(db::query_error)?;
        let meta: Value = row.try_get(1).map_err(db::query_error)?;
        ids.push(id.clone());
        originals.insert(id, meta);
    }
    for chunk in cover_id_chunks(&ids) {
        let query = format!("&filter=id:{}&field_list=id,image,name,issue_number,volume,cover_date,store_date&limit=100", chunk.join("|"));
        let mut retries = 0;
        let mut payload = None;
        while retries < 3 {
            if let Ok(p) = state
                .comicvine_limits
                .call(&state.outbound, "issues", &query, key)
                .await
            {
                payload = Some(p);
                break;
            }
            retries += 1;
            tokio::time::sleep(Duration::from_millis(100 * retries * retries)).await;
        }
        let Some(payload) = payload else {
            tracing::warn!(?chunk, "ComicVine chunk metadata fill failed after retries");
            continue;
        };
        let mut updates = Vec::new();
        for row in payload["results"].as_array().into_iter().flatten() {
            let Some(id) = row["id"].as_u64().map(|n| n.to_string()) else {
                continue;
            };
            if !chunk.contains(&id) {
                continue;
            }
            let Some(old) = originals.remove(&id) else {
                continue;
            };
            let patch = missing_fields(&old, row);
            if patch != json!({}) {
                updates.push(json!({"id":id,"original":old,"patch":patch}));
            }
        }
        if !updates.is_empty() {
            // A concurrent correction or deeper refresh always wins.
            db::checkout(state).await?.execute(
                "UPDATE external_identities e SET metadata_json=e.metadata_json::jsonb || u.patch, updated_at=now()
                 FROM jsonb_to_recordset($1) AS u(id text, original jsonb, patch jsonb)
                 WHERE e.provider='comicvine' AND e.entity_type='issue'
                   AND e.external_id=u.id AND e.metadata_json::jsonb=u.original",
                &[&Value::Array(updates)]).await.map_err(db::query_error)?;
        }
    }
    Ok(())
}

fn missing_fields(old: &Value, row: &Value) -> Value {
    let mut patch = json!({});
    if cover_from_metadata(old).is_none() {
        if let Some(cover) = cover_patch_from_provider_row(row) {
            patch = cover;
        }
    }
    for field in ["name", "issue_number", "cover_date", "store_date"] {
        if (old[field].is_null() || old[field] == "") && nonempty(&row[field]).is_some() {
            patch[field] = row[field].clone();
        }
    }
    if nonempty(&old["volume"]["name"]).is_none() && nonempty(&old["volume_name"]).is_none() {
        if let Some(name) = nonempty(&row["volume"]["name"]) {
            patch["volume_name"] = json!(name);
        }
    }
    if old["volume_id"].is_null() && old["volume"]["id"].is_null() && row["volume"]["id"].is_u64() {
        patch["volume_id"] = row["volume"]["id"].clone();
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_thor_cover_and_credits_survive_volume_repair() {
        let old = json!({"image_url":"https://example.com/373.jpg", "issue_number":"373",
            "name":"The Gift of Death", "volume_id":2294, "creator_credits":[{"id":1}]});
        let provider = json!({"id":27395,"issue_number":"373","name":"Other",
            "volume":{"id":2294,"name":"Thor"},"image":{"original_url":"https://example.com/new.jpg"}});
        assert_eq!(
            missing_fields(&old, &provider),
            json!({"volume_name":"Thor"})
        );
    }

    #[test]
    fn empty_balder_identity_gets_only_available_safe_fields() {
        let row = json!({"id":26073,"issue_number":"1","name":"The Sword of Frey",
            "volume":{"name":"Balder the Brave"},"image":{"original_url":"file:///unsafe","small_url":"https://example.com/1.jpg"}});
        let patch = missing_fields(&json!({}), &row);
        assert_eq!(
            patch,
            json!({"issue_number":"1","name":"The Sword of Frey",
            "volume_name":"Balder the Brave","primary_image":"https://example.com/1.jpg"})
        );
        assert_eq!(missing_fields(&patch, &row), json!({}));
    }
}
