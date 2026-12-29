//! Every migration file under `migrations/`, read from disk in numeric
//! version order, for tests that stop the runner before one migration.

pub fn all_migrations() -> Vec<refinery::Migration> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut entries: Vec<(i32, String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            let (prefix, _) = stem.split_once("__").unwrap();
            let version: i32 = prefix.get(1..).unwrap().parse().unwrap();
            (version, stem, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    entries.sort_by_key(|(version, _, _)| *version);
    entries
        .into_iter()
        .map(|(_, name, sql)| refinery::Migration::unapplied(&name, &sql).unwrap())
        .collect()
}
