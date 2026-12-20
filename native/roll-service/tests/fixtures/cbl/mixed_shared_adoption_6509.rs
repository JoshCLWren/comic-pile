use super::{adoption_body, authed_json, AppState, StatusCode};
use comicpile_roll_service::{db, test_support::seeded_user::seed_user};
use std::sync::Arc;

pub(super) async fn assert_mixed_race(state: &Arc<AppState>, url: &str, def_d: i32) {
    // Race a customized plain Add against the full shared definition. Both
    // paths now derive one catalog identity, so the surviving participation
    // must converge on `def_d` whichever request wins the source link.
    let (token, csrf, user_id) = seed_user(state, "cp-6509-mixed").await;
    let shared_url = format!("/api/v2/globalCblDefinitions/{def_d}/adoptions");
    let plain = authed_json(
        state,
        "POST",
        url,
        &token,
        &csrf,
        Some(adoption_body("h-6509r", "rev-6509r", "mixed-race", true)),
    );
    let shared = authed_json(state, "POST", &shared_url, &token, &csrf, None);
    let (plain, shared) = tokio::join!(plain, shared);
    let mut statuses = [plain.0, shared.0];
    statuses.sort();
    // The per-reader lock serializes the two paths. If the plain Add wins the
    // source link, the shared Add converges on its adoption and reports it
    // idempotently (200 already_adopted); if the shared Add wins, the plain
    // Add rejects the duplicate source (409). Either way there is exactly one
    // participation, which the counts below verify.
    assert!(
        statuses == [StatusCode::CREATED, StatusCode::CONFLICT]
            || statuses == [StatusCode::OK, StatusCode::CREATED],
        "plain={plain:?} shared={shared:?}"
    );
    let (winner, shared_won) = if shared.0 == StatusCode::CREATED {
        (&shared.1, true)
    } else {
        (&plain.1, false)
    };
    let winner_list = winner["custom_cbl_list_id"]
        .as_i64()
        .expect("winner list ID") as i32;
    let conn = db::checkout(state).await.expect("verify mixed race");
    let counts = conn
        .query_one(
            "SELECT
               (SELECT count(*) FROM custom_cbl_lists WHERE user_id = $1),
               (SELECT count(*) FROM global_cbl_definition_adoptions WHERE user_id = $1),
               (SELECT count(*) FROM custom_cbl_source_links WHERE user_id = $1)",
            &[&user_id],
        )
        .await
        .expect("count all winner records, including unlinked rows");
    assert_eq!(
        [counts.get::<_, i64>(0), counts.get(1), counts.get(2)],
        [1, 1, 1]
    );
    let provenance = conn
        .query_one(
            "SELECT sl.cbl_source_list_id, a.definition_id, a.id,
               (SELECT count(*)::int FROM global_cbl_definition_entries
                WHERE definition_id = a.definition_id)
             FROM custom_cbl_source_links sl
             JOIN global_cbl_definition_adoptions a USING (user_id, custom_cbl_list_id)
             WHERE sl.user_id = $1 AND sl.custom_cbl_list_id = $2",
            &[&user_id, &winner_list],
        )
        .await
        .expect("winner response list is linked to source and definition");
    assert_eq!(provenance.get::<_, i32>(0), 650962);
    let definition_id: i32 = provenance.get(1);
    assert_eq!(
        definition_id, def_d,
        "customized and shared Adds converge on one catalog definition"
    );
    if shared_won {
        assert_eq!(winner["definition_id"], definition_id);
        assert_eq!(winner["adoption_id"], provenance.get::<_, i32>(2));
    }
    assert_eq!(
        provenance.get::<_, i32>(3),
        2,
        "definition entries mirror the catalog, not the winner's subset"
    );
}
