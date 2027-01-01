#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #8311/#8367 deploy-fix: the pre-FK cleanup clears orphaned
//! `events.undo_snapshot_id` links so
//! U1798772899__fk_events_legacy_id_columns.sql can attach the FK.

use comicpile_roll_service::db;
use comicpile_roll_service::test_support;

const CLEANUP_SQL: &str = include_str!(
    "../../migrate/migrations/U1798772898__fix_undo_snapshot_id_orphans.sql"
);

const FK_SQL: &str = include_str!(
    "../../migrate/migrations/U1798772899__fk_events_legacy_id_columns.sql"
);

#[tokio::test]
async fn orphan_undo_snapshot_cleanup_preserves_event_rows_and_unblocks_fk() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let pool_conn = db::checkout(&state).await.expect("connection");
    let db_name: String = pool_conn
        .query_one("SELECT current_database()", &[])
        .await
        .unwrap()
        .get(0);
    drop(pool_conn);

    let base_url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let base = base_url
        .rsplit_once('/')
        .map(|(prefix, _)| prefix.to_string())
        .unwrap_or(base_url);
    let admin_url = format!("{base}/{db_name}");
    let (mut client, connection) = tokio_postgres::connect(&admin_url, tokio_postgres::NoTls)
        .await
        .expect("connect admin");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let tx = client.transaction().await.expect("tx");

    // Restore the pending-migration shape: the seven #8311 FKs and indexes
    // have not been added yet, so an orphaned undo_snapshot_id can exist.
    tx.batch_execute(
        "ALTER TABLE public.events \
             DROP CONSTRAINT IF EXISTS events_snoozed_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_dice_command_thread_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_dice_command_issue_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_undo_snapshot_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_prerequisite_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_list_id_fkey, \
             DROP CONSTRAINT IF EXISTS events_repair_issue_id_fkey; \
         DROP INDEX IF EXISTS public.ix_events_snoozed_thread_id; \
         DROP INDEX IF EXISTS public.ix_events_dice_command_thread_id; \
         DROP INDEX IF EXISTS public.ix_events_dice_command_issue_id; \
         DROP INDEX IF EXISTS public.ix_events_undo_snapshot_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_prerequisite_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_list_id; \
         DROP INDEX IF EXISTS public.ix_events_repair_issue_id;",
    )
    .await
    .unwrap();

    let user_id: i32 = tx
        .query_one(
            "INSERT INTO users (username, email, password_hash) \
             VALUES ('undo-orphan-cleanup', 'undo-orphan-cleanup@example.com', 'hash') \
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    let valid_event: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id) \
             VALUES ('roll', now(), $1) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);
    let snapshot_id: i32 = tx
        .query_one(
            "INSERT INTO snapshots (user_id, event_id, created_at, expires_at, snapshot_kind, schema_version) \
             VALUES ($1, $2, now(), now() + interval '90 days', 'delta', 2) RETURNING id",
            &[&user_id, &valid_event],
        )
        .await
        .unwrap()
        .get(0);
    tx.execute(
        "UPDATE events SET undo_snapshot_id = $1 WHERE id = $2",
        &[&snapshot_id, &valid_event],
    )
    .await
    .unwrap();
    let orphan_event: i32 = tx
        .query_one(
            "INSERT INTO events (type, timestamp, user_id, undo_snapshot_id) \
             VALUES ('roll', now(), $1, 2000004) RETURNING id",
            &[&user_id],
        )
        .await
        .unwrap()
        .get(0);

    let before: Vec<String> = tx
        .query(
            "SELECT (to_jsonb(e) - 'undo_snapshot_id')::text FROM public.events e ORDER BY e.id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();

    tx.batch_execute(CLEANUP_SQL).await.unwrap();

    let links: Vec<(i32, Option<i32>)> = tx
        .query(
            "SELECT id, undo_snapshot_id FROM public.events \
             WHERE id = $1 OR id = $2 ORDER BY id",
            &[&valid_event, &orphan_event],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        links,
        vec![(valid_event, Some(snapshot_id)), (orphan_event, None)],
        "only the dangling undo_snapshot_id link is cleared"
    );

    let after: Vec<String> = tx
        .query(
            "SELECT (to_jsonb(e) - 'undo_snapshot_id')::text FROM public.events e ORDER BY e.id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(before, after, "event rows stay intact; only the dead link clears");

    // Idempotent: a replay changes nothing.
    tx.batch_execute(CLEANUP_SQL).await.unwrap();
    let after_replay: Vec<String> = tx
        .query(
            "SELECT (to_jsonb(e) - 'undo_snapshot_id')::text FROM public.events e ORDER BY e.id",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(after, after_replay, "cleanup replay must be a no-op");

    // The FK migration now finds a clean table and attaches all seven FKs.
    tx.batch_execute(FK_SQL).await.unwrap();
    let fks: i64 = tx
        .query_one(
            "SELECT count(*) FROM pg_constraint k \
             JOIN pg_class c ON c.oid = k.conrelid \
             JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE k.contype = 'f' AND n.nspname = 'public' AND c.relname = 'events' \
               AND k.conname IN ( \
                   'events_snoozed_thread_id_fkey', \
                   'events_dice_command_thread_id_fkey', \
                   'events_dice_command_issue_id_fkey', \
                   'events_undo_snapshot_id_fkey', \
                   'events_repair_prerequisite_id_fkey', \
                   'events_repair_list_id_fkey', \
                   'events_repair_issue_id_fkey')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(fks, 7, "orphan cleanup must let the #8311 FK migration apply");

    let fk_links: Vec<(i32, Option<i32>)> = tx
        .query(
            "SELECT id, undo_snapshot_id FROM public.events \
             WHERE id = $1 OR id = $2 ORDER BY id",
            &[&valid_event, &orphan_event],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        fk_links,
        vec![(valid_event, Some(snapshot_id)), (orphan_event, None)],
        "valid snapshot links survive the FK migration"
    );

    tx.rollback().await.unwrap();
}
