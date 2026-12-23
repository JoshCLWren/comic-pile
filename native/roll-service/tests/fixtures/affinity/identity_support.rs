//! Shared ComicVine identity seeding for the affinity HTTP fixtures (#7579).

use super::*;

/// Stable numeric ComicVine id for a readable fixture label. The typed
/// ComicVine tables are keyed by the numeric provider id (#7577), so fixtures
/// keep their descriptive labels but insert ids production could hold.
fn comicvine_external_id(label: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in label.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash % 9_000_000_000 + 1_000_000_000).to_string()
}

pub async fn metadata_identity(
    conn: &Conn,
    issue_id: i32,
    external_id: &str,
    metadata: Value,
) -> i32 {
    let external_id = comicvine_external_id(external_id);
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'issue', $1, $2, NOW(), NOW()) RETURNING id",
            &[&external_id, &metadata],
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
