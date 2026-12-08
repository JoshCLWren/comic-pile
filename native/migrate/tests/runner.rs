# Schema fixture drift guard (issue #4735)
#
# The committed fixture is a normalized pg_dump of the public schema produced
# by applying all embedded migrations to an empty database. The test fails when
# migrations and fixture diverge; regenerate with:
#
#   UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
#     cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture
#
# ---------------------------------------------------------------------------

fn fixture_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../roll-service/tests/fixtures/schema/public_schema.sql")
}

fn pg_dump_schema(database_url: &str) -> String {
    let output = std::process::Command::new("pg_dump")
        .args([
            "--schema-only",
            "--no-owner",
            "--no-privileges",
            "--schema=public",
            "--dbname",
            database_url,
        ])
        .output()
        .unwrap_or_else(|error| panic!("failed to run pg_dump: {error}"));
    assert!(
        output.status.success(),
        "pg_dump failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("pg_dump output is utf-8")
}

fn strip_named_not_null_constraints(text: &str) -> String {
    let named_not_null_re =
        regex::Regex::new(r"(?i)\bCONSTRAINT\s+[A-Za-z_][A-Za-z0-9_]*\s+NOT\s+NULL\b").unwrap();
    named_not_null_re.replace_all(text, "NOT NULL").into_owned()
}

fn normalize_schema_dump(raw: &str) -> String {
    let set_re = regex::Regex::new(r"^SET\s+").unwrap();
    let set_config_re = regex::Regex::new(r"^SELECT pg_catalog\.set_config\(").unwrap();
    let ext_version_re = regex::Regex::new(
        r"(?i)(CREATE\s+EXTENSION\s+IF\s+NOT\s+EXISTS\s+\w+\s+WITH\s+SCHEMA\s+\w+)(?:\s+VERSION\s+[^;]+)?;",
    )
    .unwrap();
    let owner_comment_re = regex::Regex::new(r"Owner:\s*\S+").unwrap();
    let name_type_re = regex::Regex::new(r"--\s*Name:\s*([^;]+);\s*Type:\s*([^;]+);").unwrap();

    let mut filtered: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("SET ") || set_re.is_match(trimmed) {
            continue;
        }
        if set_config_re.is_match(trimmed) {
            continue;
        }
        if trimmed.starts_with("GRANT ") || trimmed.starts_with("REVOKE ") {
            continue;
        }
        if trimmed.starts_with("ALTER DEFAULT PRIVILEGES") {
            continue;
        }
        if trimmed.starts_with("\\restrict") || trimmed.starts_with("\\unrestrict") {
            continue;
        }
        if trimmed.starts_with("-- Dumped from database version")
            || trimmed.starts_with("-- Dumped by pg_dump version")
            || trimmed == "-- PostgreSQL database dump"
        {
            continue;
        }
        let mut owned = owner_comment_re.replace_all(line, "Owner: -").into_owned();
        if let Some(caps) = ext_version_re.captures(&owned) {
            let replacement = format!("{};", &caps[1]);
            owned = ext_version_re
                .replace(&owned, replacement.as_str())
                .into_owned();
        }
        owned = strip_named_not_null_constraints(&owned);
        filtered.push(owned);
    }

    let units = split_sql_units(&filtered.join("\n"));
    let mut kept: Vec<(String, String, String)> = Vec::new();
    for unit in units {
        let trimmed = unit.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.lines().all(|line| {
            let t = line.trim();
            t.is_empty() || t.starts_with("--")
        }) {
            continue;
        }
        let (kind, name) = name_type_key(trimmed, &name_type_re);
        kept.push((kind, name, trimmed.to_string()));
    }
    kept.sort();
    let mut out = kept
        .into_iter()
        .map(|(_, _, unit)| unit)
        .collect::<Vec<_>>()
        .join("\n\n")
        .push('\n');
    out
}

fn is_ignored_schema_unit(unit: &str) -> bool {
    // Ignore migration-history tables and their owned objects deliberately.
    // Match SQL identifiers, not arbitrary substrings.
    let ident_re = regex::Regex::new(r"\b(refinery_schema_history|alembic_version)\b").unwrap();
    ident_re.is_match(unit)
}

fn name_type_key(unit: &str, name_type_re: &regex::Regex) -> (String, String) {
    if let Some(caps) = name_type_re.captures(unit) {
        return (
            caps.get(2).unwrap().as_str().trim().to_string(),
            caps.get(1).unwrap().as_str().trim().to_string(),
        );
    }
    for line in unit.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with("--") {
            return ("ZZZ".to_string(), trimmed.chars().take(120).collect());
        }
    }
    ("ZZZ".to_string(), String::new())
}

fn split_sql_units(sql: &str) -> Vec<String> {
    let mut units: Vec<String> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut dollar_tag: Option<String> = None;
    let mut in_single = false;

    for line in sql.lines() {
        if current.is_empty() && line.trim().is_empty() {
            continue;
        }
        current.push(line);
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if in_single {
                if bytes[i] == b'\'' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    in_single = false;
                }
                i += 1;
                continue;
            }
            if let Some(tag) = &dollar_tag {
                if line[i..].starts_with(tag.as_str()) {
                    i += tag.len();
                    dollar_tag = None;
                    continue;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'-' && i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                break;
            }
            if bytes[i] == b'\'' {
                in_single = true;
                i += 1;
                continue;
            }
            if bytes[i] == b'$' {
                if let Some(tag) = parse_dollar_tag(&line[i..]) {
                    i += tag.len();
                    dollar_tag = Some(tag);
                    continue;
                }
            }
            i += 1;
        }
        if dollar_tag.is_none() && !in_single && line.trim_end().ends_with(';') {
            units.push(current.join("\n"));
            current.clear();
        }
    }
    if !current.is_empty() && current.iter().any(|line| !line.trim().is_empty()) {
        units.push(current.join("\n"));
    }
    units
}

fn parse_dollar_tag(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.first().copied()? != b'$' {
        return None;
    }
    if bytes.get(1).copied() == Some(b'$') {
        return Some("$$".to_string());
    }
    let mut end = 1usize;
    while end < bytes.len() {
        let b = bytes[end];
        let ok = b.is_ascii_alphanumeric() || b == b'_';
        if !ok {
            break;
        }
        end += 1;
    }
    if end > 1 && bytes.get(end).copied() == Some(b'$') {
        return Some(s[..=end].to_string());
    }
    None
}

fn normalized_migrated_schema(db: &Scratch) -> String {
    normalize_schema_dump(&pg_dump_schema(&db.url))
}

fn read_expected_fixture() -> String {
    let path = fixture_path();
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "read schema fixture {}: {error}\n\
             Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
             cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture",
            path.display()
        )
    });
    strip_named_not_null_constraints(&raw)
}

fn assert_schema_matches_fixture(actual: &str) {
    let path = fixture_path();
    if std::env::var_os("UPDATE_SCHEMA_FIXTURE").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, actual).unwrap();
        eprintln!("updated schema fixture at {}", path.display());
        return;
    }
    let expected = read_expected_fixture();
    if actual == expected {
        return;
    }
    let diff = first_diff_context(&expected, actual);
    panic!(
        "migrations and committed schema fixture diverged.\n\
         Fixture: {}\n\
         Regenerate with UPDATE_SCHEMA_FIXTURE=1 MIGRATE_TEST_DATABASE_URL=... \
         cargo test -p comicpile-migrate --test runner schema_fixture -- --nocapture\n\n\
         {diff}",
        path.display()
    );
}

fn first_diff_context(expected: &str, actual: &str) -> String {
    let exp: Vec<&str> = expected.lines().collect();
    let act: Vec<&str> = actual.lines().collect();
    let mut i = 0usize;
    while i < exp.len() && i < act.len() && exp[i] == act[i] {
        i += 1;
    }
    let start = i.saturating_sub(3);
    let end_exp = (i + 4).min(exp.len());
    let end_act = (i + 4).min(act.len());
    let mut out = format!("first difference around line {}\n", i + 1);
    out.push_str("--- expected fixture\n");
    for (n, line) in exp[start..end_exp].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out.push_str("+++ actual migrated schema\n");
    for (n, line) in act[start..end_act].iter().enumerate() {
        out.push_str(&format!("{:>5} | {}\n", start + n + 1, line));
    }
    out
}

fn assert_schema_dump_rejects_mutation(mutated_dump: &str) {
    let expected = read_expected_fixture();
    let actual = normalize_schema_dump(mutated_dump);
    assert_ne!(
        actual, expected,
        "mutated schema should be detected as drift, but normalized dump matched fixture"
    );
}

#[tokio::test]
async fn schema_fixture_matches_migrations() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();
    drop(client);
    let actual = normalized_migrated_schema(&db);
    db.drop_database().await;
    assert_schema_matches_fixture(&actual);
}

#[tokio::test]
async fn schema_drift_check_detects_added_column_index_and_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Added column
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text;")
        .await
        .unwrap();
    // Dropped index (drop an existing index from the migrated schema)
    client
        .batch_execute("DROP INDEX public.ix_thread_status;")
        .await
        .unwrap();
    // Added constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_drift_probe CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_dropped_column() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a column first
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text;")
        .await
        .unwrap();

    // Now drop the column
    client
        .batch_execute("ALTER TABLE public.threads DROP COLUMN drift_probe_column;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_with_default() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a column with a default value
    client
        .batch_execute("ALTER TABLE public.threads ADD COLUMN drift_probe_column text DEFAULT 'default_value';")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_foreign_key_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Create a table for the foreign key
    client
        .batch_execute(
            "CREATE TABLE public.some_table (id integer PRIMARY KEY);",
        )
        .await
        .unwrap();

    // Add a foreign key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_fk FOREIGN KEY (some_id) REFERENCES public.some_table(id);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_dropped_foreign_key_constraint() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Create a table for the foreign key
    client
        .batch_execute(
            "CREATE TABLE public.some_table (id integer PRIMARY KEY);",
        )
        .await
        .unwrap();

    // Add a foreign key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_fk FOREIGN KEY (some_id) REFERENCES public.some_table(id);",
        )
        .await
        .unwrap();

    // Drop the foreign key constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_fk;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_primary_key_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a primary key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_pk PRIMARY KEY (id);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_primary_key_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a primary key constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_pk PRIMARY KEY (id);",
        )
        .await
        .unwrap();

    // Drop the primary key constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_pk;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_unique_constraint_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a unique constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_unique UNIQUE (some_column);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_unique_constraint_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a unique constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_unique UNIQUE (some_column);",
        )
        .await
        .unwrap();

    // Drop the unique constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_unique;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_check_constraint_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a CHECK constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_check CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_check_constraint_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a CHECK constraint
    client
        .batch_execute(
            "ALTER TABLE public.threads ADD CONSTRAINT ck_threads_check CHECK (char_length(title) > 0);",
        )
        .await
        .unwrap();

    // Drop the CHECK constraint
    client
        .batch_execute("ALTER TABLE public.threads DROP CONSTRAINT ck_threads_check;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_new_table_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a new table
    client
        .batch_execute(
            "CREATE TABLE public.new_table (id integer PRIMARY KEY, name text);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_new_table_dropping() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a new table
    client
        .batch_execute(
            "CREATE TABLE public.new_table (id integer PRIMARY key, name text);",
        )
        .await
        .unwrap();

    // Drop the new table
    client
        .batch_execute("DROP TABLE public.new_table;")
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_sequence_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a sequence
    client
        .batch_execute(
            "CREATE SEQUENCE public.new_sequence START 1 INCREMENT 1;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_default_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a default value to a column
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET DEFAULT 'default_value';",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_trigger_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a trigger
    client
        .batch_execute(
            "CREATE TRIGGER trg_threads_insert ON public.threads FOR INSERT EXECUTE FUNCTION public.handle_thread_insert();",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_partition_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a partition
    client
        .batch_execute(
            "CREATE TABLE public.threads_partition (LIKE public.threads INCLUDING ALL);",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_view_addition() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Add a view
    client
        .batch_execute(
            "CREATE VIEW public.threads_view AS SELECT id, title FROM public.threads;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_type_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Change column type from text to varchar
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column TYPE varchar;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_nullability_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Make a column NOT NULL
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET NOT NULL;",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}

#[tokio::test]
async fn schema_drift_check_detects_column_default_change() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Change column default
    client
        .batch_execute(
            "ALTER TABLE public.threads ALTER COLUMN drift_probe_column SET DEFAULT '';",
        )
        .await
        .unwrap();

    let mutated_dump = pg_dump_schema(&db.url);
    assert_schema_dump_rejects_mutation(&mutated_dump);
    drop(client);
    db.drop_database().await;
}