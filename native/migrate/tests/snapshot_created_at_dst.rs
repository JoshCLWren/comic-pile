#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #7603: `snapshots.created_at` must become/remain timestamptz without
//! changing stored instants or undo ordering across a DST boundary.
//!
//! Production databases still have `timestamp without time zone` wall-clock
//! values written as UTC; fresh databases from `V1__baseline.sql` already
//! have `timestamptz`. Both cases must be correct even when the migration
//! session's TimeZone is non-UTC: an unconditional
//! `USING created_at AT TIME ZONE 'UTC'` on an already-timestamptz column
//! reinterprets each instant in the session TimeZone and corrupts data.

use std::time::{SystemTime, UNIX_EPOCH};

use comicpile_migrate::{connect, run};
use tokio_postgres::Client;

/// Unix-seconds version of `U1798816730__schema_says_what_data_is.sql`.
const SNAPSHOT_CONVERSION_VERSION: i32 = 1_798_816_730;

mod embedded {
    refinery::embed_migrations!("migrations");
}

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

fn temp_db_name(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}_{}_{}", std::process::id(), nanos)
}

/// Apply everything before the snapshot conversion migration, using the
/// committed embedded migrations, on a fresh database.
async fn migrate_before_snapshot_conversion(client: &mut Client) {
    let mut runner = embedded::migrations::runner();
    runner.set_migration_table_name("public.refinery_schema_history");
    runner
        .set_target(refinery::Target::Version(SNAPSHOT_CONVERSION_VERSION - 1))
        .run_async(client)
        .await
        .expect("apply migrations before snapshot conversion");
    // The baseline leaves session settings such as an empty search_path behind;
    // the real runner resets them after every migration run.
    client
        .batch_execute("RESET ALL")
        .await
        .expect("reset session settings after partial migrations");
}

async fn set_non_utc_session_timezone(client: &Client) {
    // America/Chicago falls back at 2026-11-01 07:00 UTC: local 01:30 occurs
    // twice, at 06:30 UTC (CDT) and 07:30 UTC (CST).
    client
        .batch_execute("SET TIME ZONE 'America/Chicago'")
        .await
        .expect("set non-UTC session timezone");
    let timezone: String = client
        .query_one("SHOW TimeZone", &[])
        .await
        .expect("read session timezone")
        .get(0);
    assert_eq!(timezone, "America/Chicago");
}

async fn seed_dst_snapshots(client: &Client) {
    // Snapshot 99302 is the later fall-back instant (07:30 UTC) but has a
    // smaller id than the earlier repeated-wall-clock snapshot 99303
    // (06:30 UTC), so undo ordering must use the instant rather than a
    // wall-clock tie broken by id.
    client
        .batch_execute(
            r#"
            INSERT INTO public.users (id, username, created_at)
            VALUES (99101, 'dst-undo', '2026-01-01T00:00:00Z');

            INSERT INTO public.events (id, user_id, type, "timestamp")
            VALUES
                (99201, 99101, 'roll', '2026-11-01T05:30:00Z'),
                (99203, 99101, 'roll', '2026-11-01T06:30:00Z'),
                (99202, 99101, 'roll', '2026-11-01T07:30:00Z');

            INSERT INTO public.snapshots
                (id, user_id, event_id, created_at, expires_at, snapshot_kind, schema_version)
            VALUES
                (99301, 99101, 99201, '2026-11-01T05:30:00Z', '2099-01-01T00:00:00Z', 'delta', 2),
                (99302, 99101, 99202, '2026-11-01T07:30:00Z', '2099-01-01T00:00:00Z', 'delta', 2),
                (99303, 99101, 99203, '2026-11-01T06:30:00Z', '2099-01-01T00:00:00Z', 'delta', 2);
            "#,
        )
        .await
        .expect("seed DST snapshot fixtures");
}

async fn column_data_type(client: &Client) -> String {
    client
        .query_one(
            "SELECT data_type FROM information_schema.columns \
             WHERE table_schema = 'public' AND table_name = 'snapshots' \
               AND column_name = 'created_at'",
            &[],
        )
        .await
        .expect("read snapshots.created_at type")
        .get(0)
}

async fn assert_instants_and_undo_order(client: &Client) {
    assert_eq!(
        column_data_type(client).await,
        "timestamp with time zone",
        "snapshots.created_at must be timestamptz"
    );

    let rows: Vec<(i32, String)> = client
        .query(
            r#"SELECT id, to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
               FROM public.snapshots
               WHERE user_id = 99101
               ORDER BY id"#,
            &[],
        )
        .await
        .expect("read snapshot instants")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        rows,
        vec![
            (99301, "2026-11-01T05:30:00Z".to_string()),
            (99302, "2026-11-01T07:30:00Z".to_string()),
            (99303, "2026-11-01T06:30:00Z".to_string()),
        ],
        "stored snapshot instants must be unchanged"
    );

    // Same selection rule as roll-service's LATEST_DELTA_SQL.
    let latest: i32 = client
        .query_one(
            r#"SELECT id FROM public.snapshots
               WHERE user_id = 99101
                 AND snapshot_kind = 'delta'
                 AND schema_version = 2
                 AND event_id IS NOT NULL
                 AND expires_at > NOW()
               ORDER BY created_at DESC, id DESC
               LIMIT 1"#,
            &[],
        )
        .await
        .expect("select latest delta across DST fall-back")
        .get(0);
    assert_eq!(
        latest, 99302,
        "undo ordering must pick the later instant across DST fall-back"
    );
}

async fn fresh_temp_db(prefix: &str) -> (Client, Client, String) {
    let admin = admin_url();
    let temp_db = temp_db_name(prefix);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let client = connect(&temp_url).await.expect("connect temp db");
    (admin_client, client, temp_db)
}

#[tokio::test]
async fn fresh_timestamptz_database_preserves_instants_and_dst_undo_order() {
    let (admin_client, mut client, temp_db) = fresh_temp_db("comicpile_snapshot_dst_fresh").await;
    migrate_before_snapshot_conversion(&mut client).await;
    set_non_utc_session_timezone(&client).await;
    assert_eq!(column_data_type(&client).await, "timestamp with time zone");

    seed_dst_snapshots(&client).await;
    assert_instants_and_undo_order(&client).await;

    // The non-UTC session timezone must still be active when the guarded
    // conversion migration runs.
    let timezone: String = client
        .query_one("SHOW TimeZone", &[])
        .await
        .expect("read session timezone")
        .get(0);
    assert_eq!(timezone, "America/Chicago");

    run(&mut client).await.expect("run remaining migrations");
    assert_instants_and_undo_order(&client).await;

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}

#[tokio::test]
async fn naive_timestamp_conversion_interprets_utc_wall_values_across_dst() {
    let (admin_client, mut client, temp_db) = fresh_temp_db("comicpile_snapshot_dst_naive").await;
    migrate_before_snapshot_conversion(&mut client).await;
    set_non_utc_session_timezone(&client).await;

    // Simulate production's still-naive column, then write UTC wall-clock
    // values directly as the old writers did.
    client
        .batch_execute(
            "ALTER TABLE public.snapshots \
             ALTER COLUMN created_at TYPE timestamp without time zone \
             USING created_at AT TIME ZONE 'UTC'",
        )
        .await
        .expect("simulate legacy timestamp without time zone column");
    seed_dst_snapshots(&client).await;

    run(&mut client).await.expect("run remaining migrations");
    assert_instants_and_undo_order(&client).await;

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
