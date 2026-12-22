//! Explain production statements on the canonical test schema. Turning off
//! sequential scans tests whether an index path *exists*, not whether a small
//! test fixture is large enough for the planner to choose it normally.

use serde_json::Value;
use std::collections::BTreeSet;
use tokio_postgres::{types::ToSql, Client};

fn check_plan(document: &Value, guarded: &[&str]) -> Result<(), String> {
    if guarded.is_empty() {
        return Err("no guarded relations supplied".into());
    }
    let root = document.pointer("/0/Plan").ok_or("missing EXPLAIN root")?;
    let mut pending = vec![root];
    let mut seen = BTreeSet::new();
    while let Some(node) = pending.pop() {
        let kind = node["Node Type"].as_str().ok_or("missing plan node type")?;
        if let Some(table) = node["Relation Name"].as_str() {
            if guarded.contains(&table) {
                seen.insert(table);
                if kind == "Seq Scan" {
                    return Err(format!("Seq Scan on {table} (alias {})", node["Alias"]));
                }
            }
        }
        if let Some(children) = node.get("Plans") {
            pending.extend(children.as_array().ok_or("invalid EXPLAIN children")?);
        }
    }
    for table in guarded {
        if !seen.contains(table) {
            return Err(format!("guarded relation {table} absent from plan"));
        }
    }
    Ok(())
}

pub(crate) async fn assert_index_path(
    client: &mut Client,
    sql: &str,
    params: &[&(dyn ToSql + Sync)],
    guarded: &[&str],
) -> Result<(), String> {
    let txn = client.transaction().await.map_err(|e| e.to_string())?;
    txn.batch_execute("SET LOCAL enable_seqscan = off")
        .await
        .map_err(|e| e.to_string())?;
    let row = txn
        .query_one(&format!("EXPLAIN (FORMAT JSON) {sql}"), params)
        .await;
    txn.rollback().await.map_err(|e| e.to_string())?;
    let plan = row
        .map_err(|e| format!("EXPLAIN failed: {e:?}"))?
        .try_get::<_, Value>(0)
        .map_err(|e| e.to_string())?;
    check_plan(&plan, guarded)
}

#[tokio::test]
async fn index_path_rejects_missing_index_and_accepts_the_identical_lookup_after_indexing() {
    let state = super::test_state(1).await.expect("local test database");
    let mut conn = crate::db::checkout(&state).await.expect("connection");
    conn.batch_execute("CREATE TEMP TABLE plan_fixture (lookup integer)")
        .await
        .unwrap();
    let sql = "SELECT lookup FROM plan_fixture WHERE lookup = $1";
    let show = "SHOW enable_seqscan";
    let before: String = conn.query_one(show, &[]).await.unwrap().get(0);
    let error = assert_index_path(&mut conn, sql, &[&7i32], &["plan_fixture"])
        .await
        .unwrap_err();
    assert!(error.contains("Seq Scan on plan_fixture"), "{error}");
    conn.batch_execute("CREATE INDEX ON plan_fixture (lookup)")
        .await
        .unwrap();
    assert_index_path(&mut conn, sql, &[&7i32], &["plan_fixture"])
        .await
        .unwrap();
    let after: String = conn.query_one(show, &[]).await.unwrap().get(0);
    assert_eq!(before, after, "planner setting leaked from guard");
}

#[test]
fn index_path_visits_nested_nodes_and_requires_the_guarded_relation_to_appear() {
    let plan = serde_json::json!([{"Plan":{"Node Type":"Append","Plans":[
        {"Node Type":"Seq Scan","Relation Name":"small_lookup"},
        {"Node Type":"Nested Loop","Plans":[{"Node Type":"Seq Scan","Relation Name":"events","Alias":"e"}]}
    ]}}]);
    assert!(check_plan(&plan, &["events"])
        .unwrap_err()
        .contains("Seq Scan on events"));
    assert!(check_plan(&plan, &["threads"])
        .unwrap_err()
        .contains("absent"));
}
