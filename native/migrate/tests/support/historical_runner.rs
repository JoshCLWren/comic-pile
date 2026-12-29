//! Apply a real migration prefix for tests that replay frozen historical SQL.

#[path = "migration_files.rs"]
mod migration_files;

use refinery::Runner;
use tokio_postgres::Client;

pub async fn migrate_before(client: &mut Client, cutoff: i32) {
    let mut migrations = migration_files::all_migrations();
    assert!(
        migrations
            .iter()
            .any(|migration| migration.version() == cutoff),
        "historical cutoff migration {cutoff} does not exist"
    );
    migrations.retain(|migration| migration.version() < cutoff);
    let mut runner = Runner::new(&migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
    client.batch_execute("RESET ALL").await.unwrap();
}
