//! Real-migration discovery shared by the #7648 receipt migration tests.

use tokio_postgres::Client;

/// The repository's real migrations, sorted the way the runner applies them,
/// as `(version, filename stem, SQL)`.
pub fn real_migrations() -> Vec<(i32, String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut migrations: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem
                .split_once("__")
                .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()));
            let version: i32 = prefix
                .get(1..)
                .unwrap_or_else(|| panic!("invalid migration prefix: {}", path.display()))
                .parse()
                .unwrap_or_else(|_| panic!("invalid migration version: {}", path.display()));
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    migrations.sort_by_key(|(version, _, _)| *version);
    migrations
}

/// Version of the #7648 migration under test.
pub fn target_version(migrations: &[(i32, String, String)]) -> i32 {
    migrations
        .iter()
        .find(|(_, name, _)| name.ends_with("__idempotency_receipt_tables"))
        .map(|(version, _, _)| *version)
        .expect("the #7648 idempotency receipt migration exists")
}

/// Refinery migrations, optionally excluding one version.
pub fn refinery_migrations(
    migrations: &[(i32, String, String)],
    exclude: Option<i32>,
) -> Vec<refinery::Migration> {
    migrations
        .iter()
        .filter(|(version, _, _)| Some(*version) != exclude)
        .map(|(_, name, sql)| refinery::Migration::unapplied(name, sql).unwrap())
        .collect()
}

pub async fn run_migrations(client: &mut Client, migrations: &[refinery::Migration]) {
    let mut runner = refinery::Runner::new(migrations);
    runner.set_migration_table_name("public.refinery_schema_history");
    runner.run_async(client).await.unwrap();
}
