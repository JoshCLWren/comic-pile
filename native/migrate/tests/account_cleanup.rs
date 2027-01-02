#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{SystemTime, UNIX_EPOCH};

use comicpile_migrate::{connect, run};

fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required")
}

fn with_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let prefix = base.rsplit_once('/').map(|(p, _)| p).expect("url path");
    match query {
        Some(query) => format!("{prefix}/{db}?{query}"),
        None => format!("{prefix}/{db}"),
    }
}

#[tokio::test]
async fn purge_removes_linked_snapshots_events_and_order_items() {
    let admin = admin_url();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let temp_db = format!("comicpile_purge_{}_{}", std::process::id(), nanos);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let mut client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client).await.expect("run migrations");

    let result = client
        .batch_execute(
            r#"
            DO $test$
            DECLARE
                owner_id integer;
                tid integer;
                eid integer;
                oid_value integer;
                victim integer;
                survivor integer;
            BEGIN
                IF to_regclass('public.recommendation_contexts') IS NOT NULL
                   OR to_regclass('public.recommendation_candidates') IS NOT NULL
                   OR to_regclass('public.recommendation_candidate_factors') IS NOT NULL
                   OR to_regclass('public.event_recommendation_contexts') IS NULL
                   OR to_regclass('public.event_recommendation_context_candidate_weights') IS NULL THEN
                    RAISE EXCEPTION 'unexpected recommendation schema after retirement';
                END IF;

                IF to_regclass('public.metron_series_facts') IS NOT NULL
                   OR to_regclass('public.migration_data_deletion_audit') IS NOT NULL
                   OR to_regclass('public.metron_issue_facts') IS NULL
                   OR to_regclass('public.series_publication_status') IS NULL THEN
                    RAISE EXCEPTION 'unexpected schema after removing unused tables';
                END IF;

                FOREACH owner_id IN ARRAY ARRAY[51001, 51002] LOOP
                    INSERT INTO users (id, username, created_at)
                    VALUES (owner_id, 'purge-test-' || owner_id, now());
                    INSERT INTO threads (title, status, queue_position, created_at, user_id, issues_remaining)
                    VALUES ('Purge fixture', 'active', 1, now(), owner_id, 1) RETURNING id INTO tid;
                    INSERT INTO events (type, "timestamp", user_id, thread_id)
                    VALUES ('roll', now(), owner_id, tid) RETURNING id INTO eid;
                    INSERT INTO snapshots (user_id, created_at, event_id, snapshot_kind)
                    VALUES (owner_id, now(), eid, 'delta');
                    INSERT INTO reading_orders (name, user_id)
                    VALUES ('Order ' || owner_id, owner_id) RETURNING id INTO oid_value;
                    INSERT INTO reading_order_items (reading_order_id, thread_id, position)
                    VALUES (oid_value, tid, 1);
                END LOOP;

                victim := 51001;
                survivor := 51002;
                PERFORM public.purge_account(victim, 'purge regression test');
                IF EXISTS (SELECT FROM users WHERE id = victim)
                   OR EXISTS (SELECT FROM threads WHERE user_id = victim)
                   OR EXISTS (SELECT FROM snapshots WHERE user_id = victim)
                   OR EXISTS (SELECT FROM events WHERE user_id = victim)
                   OR EXISTS (SELECT FROM reading_orders WHERE user_id = victim)
                   OR NOT EXISTS (
                       SELECT FROM users u JOIN threads t ON t.user_id = u.id
                       JOIN events e ON e.thread_id = t.id
                       JOIN snapshots s ON s.event_id = e.id
                       JOIN reading_order_items i ON i.thread_id = t.id
                       JOIN reading_orders o ON o.id = i.reading_order_id
                       WHERE u.id = survivor AND o.user_id = survivor
                   ) THEN
                    RAISE EXCEPTION 'purge failed to isolate account data';
                END IF;
            END;
            $test$;
            "#,
        )
        .await;

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
    result.expect("purge linked account data");
}

#[tokio::test]
async fn events_user_id_must_not_be_null() {
    let admin = admin_url();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let temp_db = format!("comicpile_null_user_id_{}_{}", std::process::id(), nanos);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let mut client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client).await.expect("run migrations");

    // Create a user and thread so we have valid foreign keys
    client
        .batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (99001, 'null-user-test', now())",
        )
        .await
        .expect("insert user");
    let tid: i32 = client
        .query_one(
            "INSERT INTO threads (title, status, queue_position, created_at, user_id, issues_remaining) \
             VALUES ('Null user test', 'active', 1, now(), 99001, 0) RETURNING id",
            &[],
        )
        .await
        .expect("insert thread")
        .get(0);

    // The owner trigger fills a missing user_id from an owned reference, so the
    // stored row still has an owner.
    let owner: i32 = client
        .query_one(
            "INSERT INTO events (type, \"timestamp\", user_id, thread_id) \
             VALUES ('roll', now(), NULL, $1) RETURNING user_id",
            &[&tid],
        )
        .await
        .expect("insert event with an inferable owner")
        .get(0);
    assert_eq!(owner, 99001, "the owner must come from the thread");

    // With no reference to infer an owner from, the insert must fail.
    let err = client
        .execute(
            "INSERT INTO events (type, \"timestamp\", user_id) VALUES ('delete', now(), NULL)",
            &[],
        )
        .await
        .expect_err("inserting an event with no owner should fail");

    let err_code = err.as_db_error().map(|e| e.code().code()).unwrap_or("");
    assert_eq!(
        err_code, "23502",
        "NULL user_id should violate NOT NULL constraint: {}",
        err
    );

    // The column itself is constrained, not only the trigger.
    let nullable: String = client
        .query_one(
            "SELECT is_nullable::text FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'user_id'",
            &[],
        )
        .await
        .expect("read column nullability")
        .get(0);
    assert_eq!(nullable, "NO", "events.user_id must be NOT NULL");

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}

#[tokio::test]
async fn events_unknown_status_must_fail() {
    let admin = admin_url();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let temp_db = format!("comicpile_unknown_status_{}_{}", std::process::id(), nanos);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let mut client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client).await.expect("run migrations");

    // Create a user and thread so we have valid foreign keys
    client
        .batch_execute(
            "INSERT INTO users (id, username, created_at) VALUES (99002, 'unknown-status-test', now())",
        )
        .await
        .expect("insert user");
    let tid: i32 = client
        .query_one(
            "INSERT INTO threads (title, status, queue_position, created_at, user_id, issues_remaining) \
             VALUES ('Unknown status test', 'active', 1, now(), 99002, 0) RETURNING id",
            &[],
        )
        .await
        .expect("insert thread")
        .get(0);

    // Attempting to insert an event with an unknown status should fail with a constraint violation
    let err = client
        .execute(
            "INSERT INTO events (type, \"timestamp\", user_id, thread_id) \
             VALUES ('unknown_status', now(), 99002, $1)",
            &[&tid],
        )
        .await
        .expect_err("inserting unknown status should fail");

    let err_code = err.as_db_error().map(|e| e.code().code()).unwrap_or("");
    assert_eq!(
        err_code, "23514",
        "unknown status should violate ck_events_type check: {}",
        err
    );

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
