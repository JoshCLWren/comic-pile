#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #6336: series-identity and year-suffixed title adoption preview.

use super::*;

/// #6336: a source-only row is recognized when the reader already owns the
/// issue number in a thread confirmed to the same Comic Vine volume, even when
/// the thread title differs, and title fallback ignores a stored volume year.
#[tokio::test]
async fn adoption_preview_resolves_series_identity_and_year_suffixed_titles() {
    let (state, token, _csrf, _guard) = setup().await;
    let user_id = me_id(&state, &token).await;
    seed_overlap_scenario(&state, user_id).await;
    let conn = state.pool.get().await.unwrap();
    conn.batch_execute(&format!(
        r#"
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (41, '{MIRROR_REPOSITORY}-extra', 'rev-41', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (41, 41, 'DC/Extra/Extra.cbl', 'Extra', 2, 'h-ex', 'rev-41', TRUE, NOW(), NOW());
        INSERT INTO external_identities
          (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
        VALUES
          (50, 'comicvine', 'issue', '4000-unknown', '{{}}'::json, NOW(), NOW()),
          (51, 'comicvine', 'issue', '4000-unknown2', '{{}}'::json, NOW(), NOW());
        INSERT INTO cbl_source_entries
          (id, list_id, "position", series_name, issue_number, volume_year,
           publication_year, external_issue_identity_id, external_series_identity_id, created_at)
        VALUES
          (50, 41, 1, 'Beta', '5', NULL, NULL, 50, 43, NOW()),
          (51, 41, 2, 'Epsilon', '3', NULL, NULL, 51, NULL, NOW());
        INSERT INTO threads (id, user_id, title, issues_remaining, queue_position, status, total_issues, reading_progress, created_at)
        VALUES
          (942, {user_id}, 'Gamma (2001)', 1, 92, 'active', 1, 'in_progress', NOW()),
          (943, {user_id}, 'Epsilon (1990)', 1, 93, 'active', 1, 'in_progress', NOW());
        INSERT INTO issues (id, thread_id, issue_number, position, status, created_at)
        VALUES (9421, 942, '5', 1, 'unread', NOW()), (9431, 943, '3', 1, 'unread', NOW());
        INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, evidence_source, created_at, updated_at)
        VALUES (942, 43, 'confirmed', 'test', NOW(), NOW());
        "#
    ))
    .await
    .unwrap();
    drop(conn);

    let (status, preview) = get(
        &state,
        &token,
        "/api/v1/issue-identity/cbl/41/adoption-preview",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    let entries = preview["entries"].as_array().unwrap();
    assert_eq!(entries[0]["resolved_issue_id"], 9421, "{preview}");
    assert_eq!(
        entries[0]["resolution_status"],
        "resolved_via_comicvine_series_identity"
    );
    assert_eq!(entries[1]["resolved_issue_id"], 9431, "{preview}");
    assert_eq!(
        entries[1]["resolution_status"],
        "resolved_via_title_number_fallback"
    );
}
