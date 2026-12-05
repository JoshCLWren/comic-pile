//! Volume-identity gate acceptance for the Queue mapping preview.
//!
//! Split from the inline preview tests to keep the main module within its
//! source-size ratchet while covering adoption-created series titles (#6259).

use super::*;

/// A provider volume whose identity disagrees with the owned thread is an
/// unavailable preview: no token, no rows, no writes.
#[tokio::test]
async fn v2_preview_volume_identity_mismatch_is_unavailable() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let volume = "571602";
    {
        let connection = crate::db::checkout(&state)
            .await
            .expect("connection");
        seed_v2_preview_thread(&connection, 9102, 571102, "V2 Series", 5711200, 3).await;
    }
    crate::test_support::install_test_volume_roster(
        volume,
        v2_preview_volume(volume, "An Unrelated Comic", 3),
        v2_preview_roster(volume, &["1", "2", "3"], 5718000),
    );

    let Json(preview) = load_v2_preview(state.clone(), 9102, 5711200, volume)
        .await
        .expect("v2 preview must return an unavailable scope");
    assert_eq!(preview.scope.status, "unavailable");
    assert_eq!(
        preview.scope.basis.as_deref(),
        Some("queue_thread_bootstrap_volume_identity_mismatch")
    );
    assert!(preview.preview_token.is_none());
    assert!(preview.rows.is_empty());
    assert_eq!(preview.counts.safe_exact_match, 0);
    assert_no_preview_writes(&state).await;
    crate::test_support::clear_test_volume_roster(volume);
}

/// #6259: a CBL-adoption-created thread title carries a `CBL: ` prefix and
/// a launch-year suffix. Those are display labels, so the source volume
/// must load and commit instead of being rejected as a title mismatch.
#[tokio::test]
async fn v2_preview_maps_adoption_created_series_title() {
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let volume = "571605";
    {
        let connection = crate::db::checkout(&state)
            .await
            .expect("connection");
        seed_v2_preview_thread(
            &connection,
            9105,
            571105,
            "CBL: Cosmic Odyssey (1988)",
            5711500,
            4,
        )
        .await;
    }
    crate::test_support::install_test_volume_roster(
        volume,
        v2_preview_volume(volume, "Cosmic Odyssey", 4),
        v2_preview_roster(volume, &["1", "2", "3", "4"], 5719500),
    );

    let Json(preview) = load_v2_preview(state.clone(), 9105, 5711500, volume)
        .await
        .expect("adoption-created series preview must load");
    assert_eq!(preview.scope.status, "available");
    assert_eq!(
        preview.scope.series_label.as_deref(),
        Some("Cosmic Odyssey")
    );
    assert_eq!(preview.counts.safe_exact_match, 4);
    assert_eq!(preview.rows.len(), 4);
    let token = preview
        .preview_token
        .expect("available adoption preview token");
    assert_no_preview_writes(&state).await;

    let approved: Vec<String> = preview
        .rows
        .iter()
        .filter(|row| row.default_selected)
        .map(|row| row.row_id.clone())
        .collect();
    assert_eq!(approved.len(), 4);
    let Json(committed) = v2_commit(
        state.clone(),
        9105,
        token,
        "v2-adoption-created-series",
        approved,
    )
    .await
    .expect("adoption-created series must commit");
    assert_eq!(
        committed.confirmed_issue_ids,
        vec![5711500, 5711501, 5711502, 5711503]
    );
    assert_eq!(committed.series_mapping.external_id, volume);

    let connection = crate::db::checkout(&state)
        .await
        .expect("connection");
    let series_link: bool = connection
        .query_one(
            "SELECT EXISTS (
                 SELECT 1
                 FROM thread_external_series_mappings m
                 JOIN external_identities e ON e.id = m.external_identity_id
                 WHERE m.thread_id = 571105 AND e.external_id = $1
             )",
            &[&volume],
        )
        .await
        .expect("reload adoption series link")
        .get(0);
    assert!(series_link);
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings
             WHERE status = 'confirmed' AND issue_id BETWEEN 5711500 AND 5711503",
            &[],
        )
        .await
        .expect("reload adoption issue mappings")
        .get(0);
    assert_eq!(confirmed, 4);
    crate::test_support::clear_test_volume_roster(volume);
}
