//! Read-only operator preflight for the personal-mode cutover. This is a
//! change of execution authority, not a data rewrite: the personal choices
//! already exist. Do not deploy if a newly effective graph fails validation.

use crate::{db, option_inputs, reading_snapshot_sql, ApiError};
use serde::{Deserialize, Serialize};
use tokio_postgres::{Client, IsolationLevel};

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ModeDifference {
    pub list_id: i32,
    pub definition_id: i32,
    pub personal: String,
    pub template: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReaderCheck {
    pub user_id: i32,
    pub differences: Vec<ModeDifference>,
    pub valid: bool,
}

/// Evaluate only readers for whom switching authority changes a mode.
/// The same single snapshot and strict authoring validator used by writes
/// cover *all* the reader's lists and prerequisites, not only mismatches.
/// A read-only cursor bounds memory to one complete graph at a time.
pub async fn preflight(client: &mut Client) -> Result<Vec<ReaderCheck>, ApiError> {
    let tx = client
        .build_transaction()
        .isolation_level(IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()
        .await
        .map_err(db::query_error)?;
    let sql = format!(
        r#"WITH changes AS (
            SELECT l.user_id, jsonb_agg(jsonb_build_object(
                'list_id', l.id, 'definition_id', d.id,
                'personal', l.mode, 'template', d.mode
            ) ORDER BY l.id)::text AS differences
            FROM custom_cbl_lists l
            JOIN global_cbl_definition_adoptions a
              ON a.custom_cbl_list_id = l.id AND a.user_id = l.user_id
            JOIN global_cbl_definitions d ON d.id = a.definition_id
            WHERE l.mode IS DISTINCT FROM d.mode
            GROUP BY l.user_id
        )
        SELECT c.user_id, c.differences, graph.payload
        FROM changes c
        CROSS JOIN LATERAL (
            WITH me AS (SELECT c.user_id AS user_id),
            {}, {}
            SELECT value::text AS payload FROM snapshot
        ) graph"#,
        reading_snapshot_sql::snapshot_ctes(),
        reading_snapshot_sql::snapshot_projection()
    );
    let portal = tx.bind(sql.as_str(), &[]).await.map_err(db::query_error)?;
    let mut checks = Vec::new();
    while let Some(row) = tx
        .query_portal(&portal, 1)
        .await
        .map_err(db::query_error)?
        .pop()
    {
        let differences: Vec<ModeDifference> =
            serde_json::from_str(row.try_get(1).map_err(db::query_error)?)
                .map_err(|_| ApiError::Internal("Invalid mode comparison".into()))?;
        let snapshot = serde_json::from_str(row.try_get(2).map_err(db::query_error)?)
            .map_err(|_| ApiError::Internal("Invalid reading snapshot".into()))?;
        let inputs = option_inputs::assemble_snapshot(snapshot)?;
        let valid = differences.iter().all(|change| {
            inputs
                .lists
                .iter()
                .any(|list| list.list_id == change.list_id && list.mode == change.personal)
        }) && option_inputs::validated(inputs).is_ok();
        checks.push(ReaderCheck {
            user_id: row.try_get(0).map_err(db::query_error)?,
            differences,
            valid,
        });
    }
    tx.rollback().await.map_err(db::query_error)?;
    checks.sort_by_key(|check| check.user_id);
    Ok(checks)
}
