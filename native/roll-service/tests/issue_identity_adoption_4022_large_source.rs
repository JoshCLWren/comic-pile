#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Native HTTP regressions for #4022: source-linked, owner-scoped canonical
//! Reading List adoption. Every assertion below runs against real PostgreSQL
//! through the mounted router; the legacy continuity Plan is never the adoption
//! identity.
//!
//! Split out of `issue_identity.rs` so each binary stays under the 500-line
//! source ratchet while keeping the same disposable-PostgreSQL scaffolding.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::AppState;
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

#[path = "issue_identity_adoption_support/support.rs"]
mod support;

use support::{adoption_body, get, post_json, setup};

#[tokio::test]
async fn adoption_commit_does_not_truncate_large_source_issue_4022() {
    let (state, token, csrf, _guard) = setup().await;
    let (_, me) = get(&state, &token, "/api/v2/auth/me").await;
    let real_user = me["id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (5, 1, 'DC/Big/Big.cbl', 'Big Source', 1001, 'h-big', 'rev-1', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT 500000 + g, 'comicvine', 'issue', 'CV-BIG-' || g, '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, 1000) g;
        INSERT INTO threads
          (id, title, issues_remaining, queue_position, status, created_at, user_id)
        SELECT 500000 + g, 'Big ' || g, 1, g::int, 'active', NOW(), {real_user}
        FROM generate_series(0, 1000) g;
        INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
        SELECT 500000 + g, 500000 + g, (g + 1)::text, 'unread', NOW(), 0
        FROM generate_series(0, 1000) g;
        INSERT INTO issue_external_identity_mappings
          (issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at)
        SELECT 500000 + g, 500000 + g, 'confirmed', 'cbl_adoption_commit', '{{}}'::json, NOW(), NOW()
        FROM generate_series(0, 1000) g;
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 600000 + g, 5, g::int, 'Big Series', (g + 1)::text, 2000, 2000,
               500000 + g, NULL, NOW()
        FROM generate_series(0, 1000) g;
        "#
    ))
    .await
    .unwrap();
    drop(conn);

    let (status, body) = post_json(
        &state,
        &token,
        &csrf,
        "/api/v2/reading-lists/5/adoption-commits",
        adoption_body(&[], &[], "rev-1", "h-big"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&serde_json::to_vec(&body).unwrap_or_default())
    );
    let list_id = body["custom_cbl_list_id"].as_i64().unwrap() as i32;
    let conn = state.pool.get().await.unwrap();
    let count: i64 = conn
        .query_one(
            "SELECT COUNT(*)::bigint FROM custom_cbl_entries WHERE list_id = $1",
            &[&list_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1001, "all 1001 adopted issues must be persisted");
}
