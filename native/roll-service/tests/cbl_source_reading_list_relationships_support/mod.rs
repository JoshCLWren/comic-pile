//! Shared fixtures for the Reading List relationship HTTP regressions (#6946).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::AppState;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// One published definition entry: a canonical identity, or a caller-owned
/// issue whose confirmed mapping has to resolve it at read time.
pub enum DefinitionEntry<'a> {
    Identity(Option<&'a String>),
    Issue(i32),
}

/// Publish a shared definition for `entries` and record `list_id` as
/// `user_id`'s adoption of it.
pub async fn seed_definition(
    state: &Arc<AppState>,
    definition_id: i32,
    authority_user_id: i32,
    adopter: (i32, i32),
    entries: &[DefinitionEntry<'_>],
    identity_ids: &HashMap<String, i32>,
) {
    let (user_id, list_id) = adopter;
    let mut sql = format!(
        "INSERT INTO global_cbl_definitions \
         (id, definition_key, name, mode, authority_user_id, created_at, updated_at) \
         VALUES ({definition_id}, 'definition-{definition_id}', 'Definition {definition_id}', \
                 'loose', {authority_user_id}, NOW(), NOW()) ON CONFLICT (id) DO NOTHING;\n"
    );
    for (position, entry) in entries.iter().enumerate() {
        let (issue_id, identity) = match entry {
            DefinitionEntry::Identity(identity) => (
                "NULL".to_string(),
                identity
                    .map(|id| identity_ids[id].to_string())
                    .unwrap_or_else(|| "NULL".to_string()),
            ),
            DefinitionEntry::Issue(issue_id) => (issue_id.to_string(), "NULL".to_string()),
        };
        sql.push_str(&format!(
            "INSERT INTO global_cbl_definition_entries \
             (definition_id, position, issue_id, external_issue_identity_id, created_at) \
             SELECT {definition_id}, {position}, {issue_id}, {identity}, NOW() \
             WHERE NOT EXISTS (SELECT 1 FROM global_cbl_definition_entries \
                               WHERE definition_id = {definition_id} AND position = {position});\n"
        ));
    }
    sql.push_str(&format!(
        "INSERT INTO global_cbl_definition_adoptions \
         (definition_id, user_id, custom_cbl_list_id, adopted_at) \
         VALUES ({definition_id}, {user_id}, {list_id}, NOW());"
    ));
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&sql).await.unwrap();
}

pub fn refs(sequence: &[String]) -> Vec<DefinitionEntry<'_>> {
    sequence
        .iter()
        .map(|id| DefinitionEntry::Identity(Some(id)))
        .collect()
}

pub fn issue_refs(issue_ids: &[i32]) -> Vec<DefinitionEntry<'_>> {
    issue_ids
        .iter()
        .map(|id| DefinitionEntry::Issue(*id))
        .collect()
}

pub fn relationship(body: &Value, list_id: i64) -> &Value {
    body["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["reading_list_id"].as_i64() == Some(list_id))
        .unwrap_or_else(|| panic!("relationship for list {list_id} missing: {body}"))
}

pub fn listed_ids(body: &Value) -> Vec<i64> {
    body["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["reading_list_id"].as_i64().unwrap())
        .collect()
}

pub async fn other_user(state: &Arc<AppState>) -> i32 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(
        "INSERT INTO users (username, created_at) VALUES ('cbl-relationships-other', NOW()) \
         RETURNING id",
        &[],
    )
    .await
    .unwrap()
    .get(0)
}

pub async fn count(state: &Arc<AppState>, table: &str) -> i64 {
    let conn = state.pool.get().await.unwrap();
    conn.query_one(&format!("SELECT count(*) FROM {table}"), &[])
        .await
        .unwrap()
        .get(0)
}
