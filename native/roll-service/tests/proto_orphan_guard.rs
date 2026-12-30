//! Prototype: prove orphan-refusal against the pre-FK schema, run in a
//! dedicated single-test binary so `pin_before_migration` is safe.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use comicpile_roll_service::{config::Config, db, test_support, AppState};
use std::sync::Arc;

fn state(url: &str) -> Arc<AppState> {
    Arc::new(test_support::test_app_state(
        Config::from_lookup(|key| match key {
            "RUST_ROLL_DATABASE_URL" => Some(url.into()),
            "RUST_ROLL_JWT_SECRET" => Some(test_support::TEST_JWT_SECRET.into()),
            "RUST_ROLL_POOL_SIZE" => Some("2".into()),
            "RUST_ROLL_POOL_TIMEOUT_MS" => Some("5000".into()),
            _ => None,
        })
        .expect("canonical test config"),
    ))
}

#[tokio::test]
async fn orphan_is_refused_on_the_pre_fk_schema() {
    test_support::canonical_schema::pin_before_migration(1_797_958_347);
    let url = test_support::database_url().await;
    let state = state(&url);
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("connection");

    let fk: Option<String> = conn
        .query_opt(
            "SELECT conname FROM pg_constraint \
             WHERE conrelid = 'public.global_cbl_migration_snapshots'::regclass \
               AND conname = 'global_cbl_migration_snapshots_user_id_fkey'",
            &[],
        )
        .await
        .expect("look for the user FK")
        .map(|row| row.get(0));
    println!("pre-FK constraint present: {fk:?}");

    conn.batch_execute(
        r#"
        INSERT INTO users (id, username, created_at) VALUES
            (830901, 'snapshot-owner-8309', NOW()),
            (830902, 'list-owner-8309', NOW());
        INSERT INTO custom_cbl_lists
            (id, user_id, name, description, created_at, updated_at, mode,
             overlap_decisions_updated_at)
        VALUES
            (830911, 830902, 'list-830911', NULL, NOW(), NOW(), 'loose', NOW()),
            (830912, 830902, 'list-830912', NULL, NOW(), NOW(), 'loose', NOW());
        INSERT INTO global_cbl_migration_snapshots
            (custom_cbl_list_id, user_id, definition_key, snapshot_json)
        VALUES (830911, 830901, 'def-8309', jsonb_build_object(
                   'custom_cbl_list_id', 830911, 'user_id', 830901,
                   'name', 'list-830911', 'description', NULL, 'mode', 'loose',
                   'source_cbl_source_list_id', NULL,
                   'source_revision_sha', NULL, 'source_content_hash', NULL,
                   'entries', '[]'::jsonb)),
               (830912, 830999, 'def-8309-unprovable', jsonb_build_object(
                   'custom_cbl_list_id', 830912, 'user_id', 830999,
                   'name', 'list-830912', 'description', NULL, 'mode', 'loose',
                   'source_cbl_source_list_id', NULL,
                   'source_revision_sha', NULL, 'source_content_hash', NULL,
                   'entries', '[]'::jsonb));
        "#,
    )
    .await
    .expect("seed the unprovable orphan snapshot");

    let seeded: i64 = conn
        .query_one("SELECT COUNT(*) FROM global_cbl_migration_snapshots", &[])
        .await
        .expect("count seeded snapshots")
        .get(0);
    println!("seeded snapshots: {seeded}");

    // The historical migration's guard body (U1797958347 lines 9-32).
    let guard = r#"
DO $$
DECLARE
    repaired bigint;
    unresolved bigint;
BEGIN
    UPDATE public.global_cbl_migration_snapshots s
    SET user_id = l.user_id
    FROM public.global_cbl_migration_snapshot_fields f
    JOIN public.custom_cbl_lists l
      ON l.id = f.custom_cbl_list_id AND l.user_id = f.user_id
    JOIN public.users u ON u.id = l.user_id
    WHERE s.id = f.snapshot_id AND s.custom_cbl_list_id = l.id
      AND NOT EXISTS (SELECT 1 FROM public.users original WHERE original.id = s.user_id);
    GET DIAGNOSTICS repaired = ROW_COUNT;

    SELECT count(*) INTO unresolved
    FROM public.global_cbl_migration_snapshots s
    WHERE NOT EXISTS (SELECT 1 FROM public.users u WHERE u.id = s.user_id);
    IF unresolved <> 0 THEN
        RAISE EXCEPTION '#7598: % global CBL snapshot owner(s) cannot be recovered from matching historical and live list owners; refusing to discard or reassign history', unresolved;
    END IF;
    RAISE NOTICE '#7598: % global CBL snapshot orphan owner(s) restored; zero snapshots deleted', repaired;
END;
$$;
"#;

    let error = conn
        .batch_execute(guard)
        .await
        .expect_err("the guard must refuse the unprovable orphan owner");
    let message = error
        .as_db_error()
        .map(|db_error| db_error.message().to_owned())
        .unwrap_or_else(|| panic!("guard refusal must be a database error: {error:?}"));
    println!("guard message: {message}");
    assert!(message.contains("1 global CBL snapshot owner(s) cannot be recovered"));
    assert!(
        message.contains("refusing to discard or reassign history"),
        "{message}"
    );

    let rows = conn
        .query(
            "SELECT s.custom_cbl_list_id, s.user_id, \
                    (SELECT f.user_id FROM global_cbl_migration_snapshot_fields f \
                     WHERE f.snapshot_id = s.id) \
             FROM global_cbl_migration_snapshots s ORDER BY s.custom_cbl_list_id",
            &[],
        )
        .await
        .expect("read snapshots after refusal");
    let after: Vec<(i32, i32, i32)> = rows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    println!("snapshots after refusal: {after:?}");
}
