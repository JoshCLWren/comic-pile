#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Unresolved-conflict visibility regression for the V12 global mapping
//! backfill (#6201). Requires `RUST_ROLL_TEST_DATABASE_URL`.

use comicpile_roll_service::{
    comicvine_v2::global_mappings::{alias_key, resolve_by_alias, Scope},
    db, test_support, AppState,
};

async fn state() -> (
    std::sync::Arc<AppState>,
    tokio::sync::MutexGuard<'static, ()>,
) {
    let state = test_support::test_state(3)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

fn batman_alias() -> String {
    alias_key(Scope::Issue, "Batman", Some("2011"), Some("DC"), Some("1"))
}

/// Two non-owner users confirm different ComicVine ids for the same edition.
/// With no user-1 mapping there is no chosen canonical key: the conflict must
/// stay unresolved and be visible in the reconciliation coverage view.
#[tokio::test]
async fn no_user1_multi_conflict_is_unresolved_and_surfaced_by_coverage() {
    let (state, _guard) = state().await;
    let mut conn = db::checkout(&state).await.unwrap();
    conn.batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES \
                (1, 'owner', now()), (2, 'reader', now()), (3, 'reader2', now()); \
             INSERT INTO external_identities \
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at) \
             VALUES (100, 'comicvine', 'issue', '2001', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()), \
                    (101, 'comicvine', 'issue', '2002', '{\"volume_year\":\"2011\",\"publisher\":\"DC\"}'::json, now(), now()); \
             INSERT INTO threads \
                (id, user_id, title, issues_remaining, queue_position, status, created_at, is_test, is_blocked) \
             VALUES (10, 2, 'Batman', 1, 1, 'active', now(), false, false), \
                    (11, 3, 'Batman', 1, 1, 'active', now(), false, false); \
             INSERT INTO issues (id, thread_id, issue_number, position, status, created_at) \
             VALUES (20, 10, '1', 1, 'unread', now()), (21, 11, '1', 1, 'unread', now()); \
             INSERT INTO issue_external_identity_mappings \
                (id, issue_id, external_identity_id, status, evidence_source, evidence_json, created_at, updated_at) \
             VALUES (30, 20, 100, 'confirmed', 'reader', '{}'::json, now(), now()), \
                    (31, 21, 101, 'confirmed', 'reader2', '{}'::json, now(), now());",
        )
        .await
        .unwrap();
    conn.execute("SELECT public.refresh_comicvine_global_mappings()", &[])
        .await
        .unwrap();
    let tx = conn.transaction().await.unwrap();
    assert!(
        resolve_by_alias(&tx, Scope::Issue, &batman_alias())
            .await
            .unwrap()
            .is_none(),
        "no canonical key is chosen without user-1 evidence"
    );
    let resolution: String = tx
        .query_one(
            "SELECT resolution FROM public.comicvine_mapping_conflicts \
                 WHERE scope = 'issue' AND reason = 'conflicting_confirmations'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        resolution, "unresolved",
        "chosen IS NULL must never be labelled other_user_confirmed"
    );
    let visible: i64 = tx
        .query_one(
            "SELECT count(*) FROM public.comicvine_global_mapping_coverage \
                 WHERE scope = 'issue' AND unresolved_conflicts = 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        visible, 1,
        "coverage report must surface the genuine conflict"
    );
    tx.commit().await.unwrap();
}
