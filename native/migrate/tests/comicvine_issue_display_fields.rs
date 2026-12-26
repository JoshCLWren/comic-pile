#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7881: existing series credit links must survive the new issue ordinal.

#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;

use comicvine::Scratch;
use migration_files::all_migrations;
use refinery::Runner;

#[tokio::test]
async fn display_fields_preserve_existing_non_issue_links_and_provider_order() {
    const VERSION: i32 = 1798119223;
    let db = Scratch::create().await;
    let mut client = db.client().await;
    let all = all_migrations();
    let before = all
        .iter()
        .filter(|migration| migration.version() < VERSION)
        .cloned()
        .collect::<Vec<_>>();
    let mut runner = Runner::new(&before);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
    client
        .batch_execute(
            r#"
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES
                (214000001, 'comicvine', 'series', '4050-214000001', '{}'::json, NOW(), NOW()),
                (214000002, 'comicvine', 'issue', '4000-214000002',
                 '{"creator_credits":[{"id":214000004,"name":"First","role":"writer, artist"},
                    {"id":214000003,"name":"Second","role":"writer"}],
                   "volume":{"name":"Embedded"},"publisher":{"name":"Publisher"}}'::json,
                 NOW(), NOW());
            INSERT INTO comicvine_issue_entities
                (issue_external_identity_id, kind, comicvine_id, role)
            VALUES (214000001, 'person', 214000004, 'writer'),
                   (214000001, 'person', 214000003, 'writer'),
                   (214000001, 'person', 214000003, 'artist');
            "#,
        )
        .await
        .unwrap();
    let through = all
        .iter()
        .filter(|migration| migration.version() <= VERSION)
        .cloned()
        .collect::<Vec<_>>();
    let mut runner = Runner::new(&through);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(&mut client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();

    let rows: Vec<(i32, i64, String, i32)> = client
        .query(
            "SELECT issue_external_identity_id, comicvine_id, role, ordinal
             FROM comicvine_issue_entities
             WHERE issue_external_identity_id IN (214000001, 214000002)
             ORDER BY issue_external_identity_id, ordinal, role",
            &[],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        rows,
        [
            (214000001, 214000003, "artist".to_string(), 1),
            (214000001, 214000003, "writer".to_string(), 1),
            (214000001, 214000004, "writer".to_string(), 2),
            (214000002, 214000004, "artist".to_string(), 1),
            (214000002, 214000004, "writer".to_string(), 1),
            (214000002, 214000003, "writer".to_string(), 2),
        ]
    );
    let row = client
        .query_one(
            "SELECT volume_name, publisher_name FROM comicvine_issues
             WHERE external_identity_id = 214000002",
            &[],
        )
        .await
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "Embedded");
    assert_eq!(row.get::<_, String>(1), "Publisher");
    drop(client);
    db.drop_database().await;
}
