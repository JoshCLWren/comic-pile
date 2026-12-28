#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7598: prove the historical owner is preserved, never guessed, and that
//! the new FK, rather than the existing list FK, removes an owned snapshot.
#[allow(dead_code)] // shared scratch helper also supports empty databases
#[path = "support/comicvine.rs"]
mod comicvine;
#[allow(dead_code)] // only the migration list helpers are used here
#[path = "support/migration_scratch.rs"]
mod migration_scratch;

/// #7661 drops `snapshot_json`, which these fixtures write.
const DROP_JSON: i32 = 1798446560;

const MIGRATION: &str = include_str!("../migrations/U1797958347__fk_global_cbl_snapshot_owner.sql");

#[tokio::test]
async fn preserves_proven_history_rejects_ambiguous_ownership_and_cascades() {
    let db = comicvine::Scratch::create().await;
    let mut client = db.client().await;
    let before =
        migration_scratch::migrations_before(&migration_scratch::real_migrations(), DROP_JSON);
    migration_scratch::run_migrations(
        &mut client,
        &migration_scratch::refinery_migrations(&before, None),
    )
    .await;
    client
        .batch_execute(include_str!(
            "fixtures/global_cbl_snapshot_owner_before.sql"
        ))
        .await
        .unwrap();

    // A single ambiguous orphan aborts the entire migration, including the
    // safe repair attempted earlier. All three fixture snapshots survive.
    let tx = client.transaction().await.unwrap();
    let err = tx.batch_execute(MIGRATION).await.unwrap_err();
    tx.rollback().await.unwrap();
    assert!(err
        .as_db_error()
        .unwrap()
        .message()
        .contains("1 global CBL snapshot owner(s) cannot be recovered"));
    client
        .batch_execute(include_str!(
            "fixtures/global_cbl_snapshot_owner_resolve.sql"
        ))
        .await
        .unwrap();
    let tx = client.transaction().await.unwrap();
    tx.batch_execute(MIGRATION).await.unwrap();
    tx.commit().await.unwrap();
    client
        .batch_execute(include_str!("fixtures/global_cbl_snapshot_owner_after.sql"))
        .await
        .unwrap();
    drop(client);
    db.drop_database().await;
}
