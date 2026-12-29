//! Fixture setup for `cbl_catalog`, split out so the suite stays under its
//! file-size cap with its #7090-pattern register budget in place.

use axum::{
    body::{to_bytes, Body},
    http::{header, Request, StatusCode},
};
use comicpile_roll_service::{router, AppState};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

pub(super) async fn send(state: &Arc<AppState>, request: Request<Body>) -> (StatusCode, Value) {
    let response = router(state.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

pub(super) async fn get(state: &Arc<AppState>, token: &str, uri: &str) -> (StatusCode, Value) {
    send(
        state,
        Request::builder()
            .method("GET")
            .uri(uri)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

pub(super) async fn seed_catalog(state: &Arc<AppState>) {
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(
        "INSERT INTO cbl_sources (repository, revision_sha, synced_at, created_at, updated_at)
         VALUES ('JoshCLWren/CBL-ReadingLists', 'abc123', NOW(), NOW(), NOW());
         INSERT INTO cbl_source_lists
           (source_id, source_path, name, declared_issue_count, content_hash, revision_sha, active, created_at, updated_at)
         VALUES
           (1, 'DC/Mister Miracle (1989)/Mister Miracle.cbl', 'Mister Miracle 1989', 5, 'h-mm', 'abc123', TRUE, NOW(), NOW()),
           (1, 'DC/Mister Miracle (1989)/unsorted/Annual.cbl', 'Mister Miracle Annual', 1, 'h-mma', 'abc123', TRUE, NOW(), NOW()),
           (1, 'DC/JLI/JLI.cbl', 'JLI', 10, 'h-jli', 'abc123', TRUE, NOW(), NOW()),
           (1, 'Marvel/Events/Secret Wars.cbl', 'Secret Wars', 12, 'h-sw', 'abc123', TRUE, NOW(), NOW()),
           (1, 'Marvel/Events/Tie-ins/Crossovers.cbl', 'Secret Wars Crossovers', 3, 'h-swc', 'abc123', TRUE, NOW(), NOW()),
           (1, 'Root Reading List.cbl', 'Root Reading List', 2, 'h-root', 'abc123', TRUE, NOW(), NOW()),
           (1, 'DC/Mister Miracle (1989)/Archived.cbl', 'Archived Mister Miracle', 1, 'h-arch-mm', 'abc123', FALSE, NOW(), NOW()),
           (1, 'Archived Only/Dead.cbl', 'Archived Only', 1, 'h-arch-only', 'abc123', FALSE, NOW(), NOW()),
           (1, 'Special/Percent%List.cbl', 'Percent%List', 1, 'h-pct', 'abc123', TRUE, NOW(), NOW()),
           (1, 'Special/Under_score.cbl', 'Under_score', 1, 'h-und', 'abc123', TRUE, NOW(), NOW());
        ",
    )
    .await
    .unwrap();
}
