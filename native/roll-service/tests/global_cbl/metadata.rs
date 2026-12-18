use super::*;

/// Perform a metadata-only template edit, then a trusted entry/mode edit.
///
/// The metadata-only edit runs while each reader has a personal list and must
/// leave every personal row and entry field byte-for-byte unchanged. Returns
/// the pre-edit revision so the caller can assert stale-revision conflicts.
pub async fn rename_metadata_then_edit_entries(
    state: &Arc<AppState>,
    authority: &Reader,
    conn: &deadpool_postgres::Object,
    b_list_id: i32,
) -> String {
    let (status, detail) = authed(
        state,
        "GET",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        authority,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    let old_revision = detail["revision"].as_str().unwrap().to_owned();

    // Change only shared metadata, as the editor does when its entries and
    // mode are unchanged. Compare both personal rows and every entry field;
    // rebuilding an identical sequence would still replace entry identities
    // and could overwrite a reader-specific mode or gate.
    let participation_snapshot = r#"
        SELECT jsonb_build_object(
            'list', to_jsonb(l),
            'entries', (
                SELECT jsonb_agg(to_jsonb(e) ORDER BY e."position", e.id)
                FROM custom_cbl_entries e WHERE e.list_id = l.id
            )
        )::text
        FROM custom_cbl_lists l WHERE l.id IN (9501, $1) ORDER BY l.id"#;
    let before: Vec<String> = conn
        .query(participation_snapshot, &[&b_list_id])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(before.len(), 2);
    let (status, renamed) = authed(
        state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        authority,
        Some(json!({
            "expected_revision": old_revision,
            "name": "Shared Source Event: editorial title",
            "description": "Editorial notes only",
            "mode": detail["mode"],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["propagated_adoption_count"], 0);
    assert_eq!(
        renamed["definition"]["name"],
        "Shared Source Event: editorial title"
    );
    assert_eq!(renamed["definition"]["description"], "Editorial notes only");
    let metadata_revision = renamed["definition"]["revision"].as_str().unwrap();
    assert_ne!(metadata_revision, old_revision);
    let after: Vec<String> = conn
        .query(participation_snapshot, &[&b_list_id])
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        after, before,
        "shared metadata cannot rewrite personal rows"
    );

    // The edited mode, order, and checkpoint now affect only future adopts.
    let (status, edited) = authed(
        state,
        "PATCH",
        &format!("/api/v2/globalCblDefinitions/{SOURCE_DEF}"),
        authority,
        Some(json!({
            "expected_revision": metadata_revision,
            "name": "Shared Source Event II",
            "mode": "strict",
            "entries": [
                { "external_issue_identity_id": 8103, "issue_id": 7103,
                  "is_checkpoint": true, "checkpoint_target_issue_ids": [7101], "gate": "none" },
                { "external_issue_identity_id": 8101, "issue_id": 7101, "gate": "none" },
                { "external_issue_identity_id": 8102, "issue_id": 7102, "gate": "none" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["propagated_adoption_count"], 0);
    assert_eq!(edited["definition"]["mode"], "strict");
    assert_eq!(edited["definition"]["name"], "Shared Source Event II");
    assert_ne!(
        edited["definition"]["revision"].as_str().unwrap(),
        metadata_revision,
        "a successful edit must advance the revision"
    );

    old_revision
}
