#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7843: guarded owner delete for global CBL personal-state snapshots.
//!
//! The snapshot parent row is immutable during normal operation. A maintenance
//! transaction may opt into DELETE (account cleanup) by setting
//! `comic_pile.cbl_snapshot_maintenance = on` for the transaction. UPDATE stays
//! refused in every case, and the setting does not outlive the transaction.

use comicpile_roll_service::{config::Config, db, test_support, AppState};
use std::sync::Arc;
use tokio::sync::MutexGuard;

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("5000".into()),
            _ => None,
        })
        .unwrap(),
    ))
}

async fn database() -> (Arc<AppState>, MutexGuard<'static, ()>) {
    let url = test_support::database_url().await;
    let state = state(&url);
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn seed_snapshot_fixture(
    conn: &tokio_postgres::Client,
    authority_user_id: i32,
    owner_user_id: i32,
    definition_id: i32,
    list_id: i32,
    adoption_id: i32,
    snapshot_id: i32,
) {
    conn.batch_execute(&format!(
        r#"
        INSERT INTO users (id, username, created_at)
        VALUES ({authority_user_id}, 'snap-authority-{authority_user_id}', NOW())
        ON CONFLICT (id) DO NOTHING;
        INSERT INTO users (id, username, created_at)
        VALUES ({owner_user_id}, 'snap-owner-{owner_user_id}', NOW())
        ON CONFLICT (id) DO NOTHING;

        INSERT INTO custom_cbl_lists
            (id, user_id, name, description, created_at, updated_at, mode, overlap_decisions_updated_at)
        VALUES
            ({list_id}, {owner_user_id}, 'list-{list_id}', NULL, NOW(), NOW(), 'loose', NOW());

        INSERT INTO global_cbl_definitions
            (id, definition_key, name, description, mode, authority_user_id,
             authority_custom_cbl_list_id, source_cbl_source_list_id,
             source_revision_sha, source_content_hash, created_at, updated_at)
        VALUES
            ({definition_id}, 'def-{definition_id}', 'def-{definition_id}', NULL,
             'loose', {authority_user_id}, {list_id}, NULL, NULL, NULL, NOW(), NOW());

        INSERT INTO global_cbl_definition_adoptions
            (id, definition_id, user_id, custom_cbl_list_id, adopted_at)
        VALUES
            ({adoption_id}, {definition_id}, {owner_user_id}, {list_id}, NOW());

        INSERT INTO global_cbl_personal_state_snapshots
            (id, definition_id, adoption_id, user_id, custom_cbl_list_id,
             definition_key, captured_at)
        VALUES
            ({snapshot_id}, {definition_id}, {adoption_id}, {owner_user_id}, {list_id},
             'def-{definition_id}', NOW());

        INSERT INTO global_cbl_personal_snapshot_copies
            (snapshot_id, sequence_entry_count, state_entry_count)
        VALUES ({snapshot_id}, 0, 0);
        "#
    ))
    .await
    .expect("seed snapshot fixture");
}

fn is_snapshot_immutable_error(err: &tokio_postgres::Error) -> bool {
    err.as_db_error()
        .is_some_and(|db| db.message() == "global_cbl_personal_state_snapshots are immutable")
}

#[tokio::test]
async fn snapshot_delete_is_guarded_and_update_is_always_refused() {
    let (state, _guard) = database().await;
    let mut conn = db::checkout(&state).await.expect("connection");
    seed_snapshot_fixture(&conn, 9001, 9101, 9201, 9301, 9401, 9501).await;
    seed_snapshot_fixture(&conn, 9002, 9102, 9202, 9302, 9402, 9502).await;

    // The fixture creates a detail row per snapshot.
    let copies_before: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM global_cbl_personal_snapshot_copies WHERE snapshot_id IN (9501, 9502)",
            &[],
        )
        .await
        .expect("count copies before")
        .get(0);
    assert_eq!(copies_before, 2, "fixture must produce detail rows");

    let delete_err = conn
        .execute(
            "DELETE FROM global_cbl_personal_state_snapshots WHERE id = 9501",
            &[],
        )
        .await
        .expect_err("delete without maintenance setting must fail");
    assert!(is_snapshot_immutable_error(&delete_err));

    let tx = conn.transaction().await.expect("begin maintenance tx");
    tx.batch_execute("SET LOCAL comic_pile.cbl_snapshot_maintenance = 'on'")
        .await
        .expect("set maintenance");

    let update_err = tx
        .execute(
            "UPDATE global_cbl_personal_state_snapshots SET definition_key = 'mutated' WHERE id = 9501",
            &[],
        )
        .await
        .expect_err("update must fail even with maintenance setting");
    assert!(is_snapshot_immutable_error(&update_err));

    // The failed UPDATE aborted the transaction's statement state; roll back to
    // a clean transaction so we can exercise the allowed DELETE on the same tx.
    tx.rollback().await.expect("rollback aborted tx");

    let tx = conn.transaction().await.expect("begin delete tx");
    tx.batch_execute("SET LOCAL comic_pile.cbl_snapshot_maintenance = 'on'")
        .await
        .expect("set maintenance");
    let deleted = tx
        .execute(
            "DELETE FROM global_cbl_personal_state_snapshots WHERE id = 9501",
            &[],
        )
        .await
        .expect("delete with maintenance setting must succeed");
    assert_eq!(deleted, 1);

    let copies_after_delete: i64 = tx
        .query_one(
            "SELECT COUNT(*) FROM global_cbl_personal_snapshot_copies WHERE snapshot_id = 9501",
            &[],
        )
        .await
        .expect("count copies after delete")
        .get(0);
    assert_eq!(copies_after_delete, 0, "cascade must remove detail rows");
    tx.commit().await.expect("commit maintenance delete");

    // The setting was transaction-local: after commit the same connection must
    // refuse deletes again without opting in.
    let delete_again = conn
        .execute(
            "DELETE FROM global_cbl_personal_state_snapshots WHERE id = 9502",
            &[],
        )
        .await
        .expect_err("delete must fail again after maintenance transaction ends");
    assert!(is_snapshot_immutable_error(&delete_again));
}

#[tokio::test]
async fn deleting_user_snapshot_with_setting_does_not_touch_other_users() {
    let (state, _guard) = database().await;
    let mut conn = db::checkout(&state).await.expect("connection");
    seed_snapshot_fixture(&conn, 9001, 9101, 9201, 9301, 9401, 9501).await;
    seed_snapshot_fixture(&conn, 9002, 9102, 9202, 9302, 9402, 9502).await;

    let tx = conn.transaction().await.expect("begin maintenance tx");
    tx.batch_execute("SET LOCAL comic_pile.cbl_snapshot_maintenance = 'on'")
        .await
        .expect("set maintenance");
    // Delete the owning user (not just the snapshot row) — this is the real
    // account-cleanup case the guard was blocking.
    let deleted_users = tx
        .execute("DELETE FROM users WHERE id = 9101", &[])
        .await
        .expect("owner user delete must succeed with setting");
    assert_eq!(deleted_users, 1);
    tx.commit().await.expect("commit");

    let other_snapshots: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM global_cbl_personal_state_snapshots WHERE user_id = 9102",
            &[],
        )
        .await
        .expect("count other user snapshots")
        .get(0);
    assert_eq!(other_snapshots, 1, "other user's snapshot must remain");

    let other_copies: i64 = conn
        .query_one(
            "SELECT COUNT(*) FROM global_cbl_personal_snapshot_copies WHERE snapshot_id = 9502",
            &[],
        )
        .await
        .expect("count other user copies")
        .get(0);
    assert_eq!(other_copies, 1, "other user's detail rows must remain");

    let other_user: i64 = conn
        .query_one("SELECT COUNT(*) FROM users WHERE id = 9102", &[])
        .await
        .expect("count other user")
        .get(0);
    assert_eq!(other_user, 1, "other user must remain");
}

#[test]
fn roll_service_source_does_not_mention_snapshot_maintenance_setting() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    collect_mentions(&src, "cbl_snapshot_maintenance", &mut offenders);
    assert!(
        offenders.is_empty(),
        "native/roll-service/src must not mention the maintenance setting: {offenders:?}"
    );
}

fn collect_mentions(dir: &std::path::Path, needle: &str, offenders: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_mentions(&path, needle, offenders);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let content = std::fs::read_to_string(&path).expect("read source file");
        if content.contains(needle) {
            offenders.push(path.display().to_string());
        }
    }
}
