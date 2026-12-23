use super::Conn;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};

static NEXT_SYNTHETIC_COMICVINE_ID: AtomicI64 = AtomicI64::new(900_000_000_000_000);

pub(super) async fn metadata_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    metadata: Value,
) -> i32 {
    let external_id = external_id
        .parse::<i64>()
        .map(|_| external_id.to_owned())
        .unwrap_or_else(|_| {
            NEXT_SYNTHETIC_COMICVINE_ID
                .fetch_add(1, Ordering::Relaxed)
                .to_string()
        });
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id.as_str(), &metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings (issue_id, external_identity_id, status, \
         created_at, updated_at, evidence_json) VALUES ($1, $2, 'confirmed', NOW(), NOW(), '{}'::json)",
        &[&issue_id, &identity],
    )
    .await
    .unwrap();
    identity
}

pub(super) async fn credit_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    credits: Value,
) -> i32 {
    metadata_identity(
        conn,
        issue_id,
        external_id,
        json!({"creator_credits": credits}),
    )
    .await
}
