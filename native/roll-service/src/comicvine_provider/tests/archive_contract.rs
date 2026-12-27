//! The archive carries provider freshness and credits that have no typed ID.

use super::*;

#[tokio::test]
async fn fresh_archive_reuses_a_credit_the_typed_roster_cannot_represent() {
    let Some(state) = crate::test_support::test_state(2).await else {
        return;
    };
    let _guard = crate::test_support::reset_for_test(&state).await;
    let mut raw = deep_provider_result(29319, "2026-01-01 00:00:00");
    let credits = json!([{"name": "Archive Writer", "role": "writer"}]);
    raw["person_credits"] = credits.clone();
    let archive = json!({
        "raw_provider_payload": raw,
        "deep_metadata_refreshed_at": chrono::Utc::now().to_rfc3339(),
    });
    let identity = seed_confirmed_identity(&state, "4000-29319", &archive).await;
    let conn = db::checkout(&state).await.expect("fixture connection");
    let typed = conn
        .query_one(
            "SELECT i.comicvine_id, count(e.comicvine_id)
             FROM comicvine_issues i
             LEFT JOIN comicvine_issue_entities e
               ON e.issue_external_identity_id = i.external_identity_id AND e.kind = 'person'
             WHERE i.external_identity_id = $1 GROUP BY i.comicvine_id",
            &[&identity],
        )
        .await
        .expect("the normalizer must create the typed issue");
    assert_eq!(typed.get::<_, i64>(0), 29319);
    assert_eq!(
        typed.get::<_, i64>(1),
        0,
        "the name-only person has no typed edge"
    );
    drop(conn);

    let result = hydrate_confirmed_identity_inline(
        &state,
        1,
        1,
        Duration::from_secs(5),
        "TESTKEY123",
        false,
    )
    .await;

    assert_eq!(
        result,
        MetadataHydration::of(MetadataHydrationOutcome::Complete)
    );
    assert!(state.recording_fake().expect("provider").calls().is_empty());
    assert_eq!(
        read_metadata(&state, identity).await["raw_provider_payload"]["person_credits"],
        credits
    );
}
