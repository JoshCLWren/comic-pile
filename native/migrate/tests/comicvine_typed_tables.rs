#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7576 DB-backed checks for `U1797819713__comicvine_typed_tables`: the
//! migration applies on a database already at the schema before it, creates
//! the four typed ComicVine tables with their keys, checks and indexes, and
//! the typed rows go away with their `external_identities` row.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;

use comicvine::Scratch;
use migration_files::all_migrations;
use tokio_postgres::Client;

const TYPED_TABLES: i32 = 1797819713;

async fn exists(client: &Client, sql: &str) -> bool {
    client.query_one(sql, &[]).await.unwrap().get(0)
}

async fn fails(client: &Client, sql: &str) -> String {
    client
        .batch_execute(sql)
        .await
        .expect_err(&format!("expected a constraint error for: {sql}"))
        .as_db_error()
        .expect("a database error")
        .constraint()
        .unwrap_or_default()
        .to_string()
}

/// One ComicVine issue identity, one volume identity and one identity of
/// another provider, written before the migration runs.
const SEED: &str = r#"
    INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES
        (97601, 'comicvine', 'issue', '4000-97601', '{"id": 97601}'::json, NOW(), NOW()),
        (97602, 'comicvine', 'series', '4050-97602', '{"id": 97602}'::json, NOW(), NOW()),
        (97603, 'metron', 'issue', 'm-97603', '{}'::json, NOW(), NOW());
"#;

#[tokio::test]
async fn typed_tables_apply_on_the_previous_schema_and_hold_their_constraints() {
    use refinery::Runner;

    let db = Scratch::create().await;
    let mut client = db.client().await;
    let all = all_migrations();
    let before: Vec<refinery::Migration> = all
        .iter()
        .filter(|migration| migration.version() < TYPED_TABLES)
        .cloned()
        .collect();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client.batch_execute(SEED).await.unwrap();

    // Stop at this migration: the #7577 backfill after it fills these
    // tables, and this test writes its own typed rows below.
    let through: Vec<refinery::Migration> = all
        .iter()
        .filter(|migration| migration.version() <= TYPED_TABLES)
        .cloned()
        .collect();
    let mut runner = Runner::new(&through);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    let applied: Vec<i32> = report
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .filter(|version| *version >= TYPED_TABLES)
        .collect();
    assert_eq!(
        applied.first(),
        Some(&TYPED_TABLES),
        "the typed tables migration applies on the previous schema"
    );

    // Tables, enum, indexes and named constraints exist.
    for table in [
        "comicvine_issues",
        "comicvine_volumes",
        "comicvine_entities",
        "comicvine_issue_entities",
    ] {
        assert!(
            exists(
                &client,
                &format!("SELECT to_regclass('public.{table}') IS NOT NULL")
            )
            .await,
            "{table} must exist"
        );
    }
    let kinds: Vec<String> = client
        .query(
            "SELECT e.enumlabel::text FROM pg_enum e
             JOIN pg_type t ON t.oid = e.enumtypid
             WHERE t.typname = 'comicvine_entity_kind' ORDER BY e.enumsortorder",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(
        kinds,
        ["person", "character", "team", "story_arc", "location"]
    );
    for index in [
        "ux_comicvine_issue_entities_identity_kind_id_role",
        "ix_comicvine_issue_entities_kind_id",
        "comicvine_issues_comicvine_id_key",
        "comicvine_volumes_comicvine_id_key",
    ] {
        assert!(
            exists(
                &client,
                &format!("SELECT to_regclass('public.{index}') IS NOT NULL")
            )
            .await,
            "index {index} must exist"
        );
    }
    let fk_cascades: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_constraint
             WHERE contype = 'f' AND confdeltype = 'c'
               AND confrelid = 'public.external_identities'::regclass
               AND conrelid IN ('public.comicvine_issues'::regclass,
                                'public.comicvine_volumes'::regclass,
                                'public.comicvine_issue_entities'::regclass)",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        fk_cascades, 3,
        "each typed table cascades from its identity"
    );

    // Typed rows for the seeded identities.
    client
        .batch_execute(
            r#"
            INSERT INTO comicvine_volumes (external_identity_id, comicvine_id, name, start_year)
            VALUES (97602, 97602, 'Saga', 2012);
            INSERT INTO comicvine_issues
                (external_identity_id, comicvine_id, volume_comicvine_id, issue_number,
                 cover_date, store_date)
            VALUES (97601, 97601, 97602, '1', '2012-05-01', '2012-03-14');
            INSERT INTO comicvine_entities (kind, comicvine_id, name)
            VALUES ('person', 300, 'Writer One'), ('character', 300, 'Same Id, Other Kind');
            INSERT INTO comicvine_issue_entities
                (issue_external_identity_id, kind, comicvine_id, role)
            VALUES (97601, 'person', 300, 'writer'),
                   (97601, 'person', 300, 'penciller'),
                   (97601, 'character', 300, NULL);
            "#,
        )
        .await
        .unwrap();

    // The keys and checks reject bad rows.
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issue_entities VALUES (97601, 'person', 300, 'writer')"
        )
        .await,
        "ux_comicvine_issue_entities_identity_kind_id_role"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issue_entities VALUES (97601, 'character', 300, NULL)"
        )
        .await,
        "ux_comicvine_issue_entities_identity_kind_id_role",
        "a NULL role is still unique per issue and entity"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issue_entities VALUES (97601, 'person', 300, ' Writer')"
        )
        .await,
        "comicvine_issue_entities_role_normalized"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issue_entities VALUES (97601, 'character', 300, 'writer')"
        )
        .await,
        "comicvine_issue_entities_role_person_only"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issue_entities VALUES (97601, 'team', 999, NULL)"
        )
        .await,
        "comicvine_issue_entities_entity_fkey"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issues (external_identity_id, comicvine_id) VALUES (97603, 97601)"
        )
        .await,
        "comicvine_issues_comicvine_id_key"
    );
    assert_eq!(
        fails(
            &client,
            "INSERT INTO comicvine_issues (external_identity_id, comicvine_id) VALUES (2147000000, 1)"
        )
        .await,
        "comicvine_issues_external_identity_id_fkey"
    );

    // Deleting the identity removes its typed rows and keeps shared entities.
    client
        .batch_execute("DELETE FROM external_identities WHERE id = 97601")
        .await
        .unwrap();
    let left: (i64, i64, i64) = {
        let row = client
            .query_one(
                "SELECT (SELECT count(*) FROM comicvine_issues),
                        (SELECT count(*) FROM comicvine_issue_entities),
                        (SELECT count(*) FROM comicvine_entities)",
                &[],
            )
            .await
            .unwrap();
        (row.get(0), row.get(1), row.get(2))
    };
    assert_eq!(left, (0, 0, 2));
    let volume_left: i64 = client
        .query_one("SELECT count(*) FROM comicvine_volumes", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(volume_left, 1, "the volume has its own identity");

    drop(client);
    db.drop_database().await;
}
