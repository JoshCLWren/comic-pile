//! Canonical PostgreSQL schema fixture for native Roll tests.
//!
//! The native Roll service is a pure cutover of the Roll API: it reads and
//! writes rows and never issues schema DDL. Tests therefore must not hand-write
//! tables, either — hand-rolled fixtures only approximated production, which is
//! how a production-only schema difference escaped the suite (#4578). The
//! #4535 incident itself was ultimately an axum path-parameter defect
//! (#4583); the dead-pooled-connection retry (#4572, #4732) is a separate
//! robustness path, and a clean `pg_terminate_backend` may not exercise that
//! retry branch (#4578).
//!
//! Every test process gets a private database cloned from a template that holds
//! the committed `native/migrate/migrations` applied in order, the DML-only test
//! role's grants, and empty tables. The template is rebuilt whenever those
//! migrations change, so tests run in parallel (one process per test under
//! cargo-nextest) without sharing rows or schema edits.
//!
//! Test scaffolding only: unwraps may panic loudly in tests, never in handlers,
//! so the production `unwrap_used`/`expect_used` denies do not apply here.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::{db, AppState};

/// Numeric sort key for a migration filename: the number after the
/// one-character `V` (legacy versioned) or `U` (unversioned epoch-seconds)
/// prefix, so `V24__x.sql` sorts as 24 and `U1790000000__x.sql` as
/// 1_790_000_000 — every legacy `V<n>` file stays below any `U<epoch>` file.
fn migration_sort_key(file_name: &str) -> Option<u64> {
    let rest = match file_name.as_bytes().first() {
        Some(b'V') | Some(b'U') => &file_name[1..],
        _ => return None,
    };
    rest.split("__").next()?.parse::<u64>().ok()
}

/// Load the canonical Alembic head schema only when a test actually needs it.
///
/// `V1__baseline.sql` is the original Alembic baseline fixture; later SQL
/// migrations (legacy `V<n>` history and unversioned `U<epoch-seconds>`
/// files) advance it to the current head. Loading every migration in version
/// order keeps tests aligned with `comicpile-migrate up`.
fn canonical_schema() -> String {
    let migrations_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../migrate/migrations");
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&migrations_dir)
        .unwrap_or_else(|error| {
            panic!(
                "read migrations directory {}: {error}",
                migrations_dir.display()
            )
        })
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
        .collect();
    paths.sort_by_key(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .and_then(migration_sort_key)
            .unwrap_or_else(|| panic!("invalid migration filename: {}", path.display()))
    });
    assert!(
        !paths.is_empty(),
        "no migration SQL files found in {}",
        migrations_dir.display()
    );
    let mut schema = String::new();
    for path in paths {
        let sql = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "read canonical schema migration {}: {error}",
                path.display()
            )
        });
        schema.push_str(&sql);
        if !sql.ends_with('\n') {
            schema.push('\n');
        }
    }
    schema
}

/// Advisory-lock key that serializes the one-time schema load.
const SCHEMA_LOAD_LOCK: i64 = 4_535_000_001;

/// Create the canonical schema in `public` when this database lacks it.
///
/// Idempotent and safe for parallel test threads and binaries: a transaction
/// advisory lock plus the `public.threads` existence check mean exactly one
/// loader runs, and every other caller waits for it and then proceeds against
/// the same schema. A loader that loses the race to a duplicate-object error
/// (another process applied the fixture without our lock) rolls back and
/// re-probes instead of failing the test.
pub async fn ensure_schema(state: &AppState) {
    assert_safe_test_database(&required_test_admin_url());
    for _ in 0..3 {
        let connection = db::checkout(state).await.expect("schema connection");
        connection
            .batch_execute("BEGIN")
            .await
            .expect("schema transaction");
        connection
            .execute("SELECT pg_advisory_xact_lock($1)", &[&SCHEMA_LOAD_LOCK])
            .await
            .expect("schema load lock");
        let loaded: bool = connection
            .query_one("SELECT to_regclass('public.threads') IS NOT NULL", &[])
            .await
            .expect("schema probe")
            .get(0);
        if loaded {
            connection
                .batch_execute("COMMIT")
                .await
                .expect("schema commit");
            return;
        }
        match connection.batch_execute(&canonical_schema()).await {
            Ok(()) => {
                connection
                    .batch_execute("COMMIT")
                    .await
                    .expect("schema commit");
                return;
            }
            Err(error) if is_duplicate_object(&error) => {
                connection
                    .batch_execute("ROLLBACK")
                    .await
                    .expect("schema rollback");
            }
            Err(error) => panic!("load Alembic schema fixture: {error:?}"),
        }
    }
    let connection = db::checkout(state)
        .await
        .expect("schema recheck connection");
    let loaded: bool = connection
        .query_one("SELECT to_regclass('public.threads') IS NOT NULL", &[])
        .await
        .expect("schema recheck")
        .get(0);
    assert!(loaded, "the canonical schema never finished loading");
}

/// Whether a failed schema load collided with objects another loader created.
fn is_duplicate_object(error: &tokio_postgres::Error) -> bool {
    matches!(
        error.code().map(|code| code.code()),
        Some("42P06" | "42P07" | "42710")
    )
}

/// Empty every application table, keeping the canonical schema in place.
///
/// The table list comes from the catalog rather than a hand-written list, so new
/// migrations are covered automatically and no fixture can go stale.
pub async fn truncate_application_tables(state: &AppState) {
    assert_safe_test_database(&required_test_admin_url());
    let connection = db::checkout(state).await.expect("truncate connection");
    truncate_public_tables(&connection).await;
}

/// [`truncate_application_tables`] on a raw connection (template builds).
async fn truncate_public_tables(connection: &tokio_postgres::Client) {
    let rows = connection
        .query(
            "SELECT tablename FROM pg_tables \
             WHERE schemaname = 'public' AND tablename NOT IN ('alembic_version', 'refinery_schema_history') \
             ORDER BY tablename",
            &[],
        )
        .await
        .expect("catalog tables");
    let tables = rows
        .iter()
        .map(|row| format!("public.\"{}\"", row.get::<_, String>(0)))
        .collect::<Vec<_>>()
        .join(", ");
    connection
        .batch_execute(&format!("TRUNCATE TABLE {tables} CASCADE"))
        .await
        .expect("truncate application tables");
    // `RESTART IDENTITY` needs sequence ownership, which the DML-only test role
    // deliberately lacks. `setval` only needs UPDATE on the sequence, so reset
    // the counters the same way without granting ownership.
    connection
        .batch_execute(
            "SELECT setval(c.oid::regclass, 1, false) \
             FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
             WHERE c.relkind = 'S' AND n.nspname = 'public'",
        )
        .await
        .expect("reset application sequences");
}

/// Role every Rust test connects as.
///
/// It holds DML only, so the suite physically cannot create, alter or drop
/// persistent schema — PostgreSQL enforces the rule instead of a text linter.
/// Temporary objects are still allowed: `CREATE TEMP` needs `TEMP` on the
/// database, not `CREATE` on the schema.
const TEST_ROLE: &str = "roll_test_dml";
const TEST_ROLE_PASSWORD: &str = "roll-test-dml";

/// Require a disposable database for every database-backed Rust test.
///
/// Do not offer an implicit or opt-in "skip" path. Tests returning success
/// without executing their SQL made missing local DB configuration look green.
fn require_test_db_config(url: Option<String>, skip_requested: bool) -> String {
    assert!(
        !skip_requested,
        "RUST_ROLL_ALLOW_DB_SKIP is forbidden: database-backed Rust tests must execute"
    );
    url.expect(
        "RUST_ROLL_TEST_DATABASE_URL is required for database-backed Rust tests. \
         Set it to a disposable PostgreSQL database provisioned for the canonical \
         Alembic schema (see native/roll-service/README.md), then rerun cargo test --locked.",
    )
}

/// Refuse any database that is not a local, disposable test database.
///
/// P0 incident 2026-11-18: a test run pointed at production truncated every
/// application table. Every destructive test path (role provisioning, schema
/// load, truncate, reset) must pass through this guard first. It panics unless
/// the URL is a `postgres://`/`postgresql://` URL whose host (including any
/// `host=`/`hostaddr=` query override) is `localhost`, `127.0.0.1`, `::1` or a
/// unix-socket path, AND whose database name (including any `dbname=` override)
/// contains `test`. CI service containers satisfy this: they run on
/// `127.0.0.1` with `*_test` database names.
pub fn assert_safe_test_database(url: &str) {
    if let Err(reason) = check_safe_test_database(url) {
        panic!(
            "REFUSING to run destructive test setup: {reason}. Database-backed tests may only \
             target a disposable LOCAL Postgres (host localhost/127.0.0.1/::1/unix socket) whose \
             database name contains \"test\". Never point RUST_ROLL_TEST_DATABASE_URL at a \
             shared, staging or production database."
        );
    }
}

/// Pure host-only variant for scratch-database harnesses that connect to a
/// server-level database (for example `/postgres`) and only create/drop
/// databases they named themselves.
pub fn check_local_host(url: &str) -> Result<(), String> {
    parse_target(url).and_then(|(hosts, _)| check_hosts(&hosts))
}

fn check_hosts(hosts: &[String]) -> Result<(), String> {
    if hosts.is_empty() {
        return Err("no host in database URL (implicit host is not allowed)".to_string());
    }
    for host in hosts {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let local = matches!(host, "localhost" | "127.0.0.1" | "::1") || host.starts_with('/');
        if !local {
            return Err(format!("host {host:?} is not local"));
        }
    }
    Ok(())
}

fn check_safe_test_database(url: &str) -> Result<(), String> {
    let (hosts, database) = parse_target(url)?;
    check_hosts(&hosts)?;
    if !database.to_ascii_lowercase().contains("test") {
        return Err(format!(
            "database name {database:?} does not contain \"test\""
        ));
    }
    Ok(())
}

/// Extract (hosts, database) the way tokio-postgres would resolve them.
fn parse_target(url: &str) -> Result<(Vec<String>, String), String> {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .ok_or_else(|| "only postgres:// or postgresql:// URLs are accepted".to_string())?;
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, path) = main.split_once('/').unwrap_or((main, ""));
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let mut hosts: Vec<String> = Vec::new();
    for part in hostport.split(',').filter(|p| !p.is_empty()) {
        let host = if let Some(stripped) = part.strip_prefix('[') {
            stripped.split(']').next().unwrap_or("").to_string()
        } else {
            part.rsplit_once(':').map_or(part, |(h, _)| h).to_string()
        };
        hosts.push(percent_decode(&host));
    }
    let mut database = percent_decode(path);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        // The driver percent-decodes keys, so `%64bname=` is `dbname=`.
        match percent_decode(key).as_str() {
            "host" | "hostaddr" => {
                hosts = value.split(',').map(percent_decode).collect::<Vec<_>>();
            }
            "dbname" => database = percent_decode(value),
            _ => {}
        }
    }
    Ok((hosts, database))
}

/// Require the test admin DSN; never allow a missing env var to silently skip.
pub fn required_test_admin_url() -> String {
    let url = require_test_db_config(
        std::env::var("RUST_ROLL_TEST_DATABASE_URL").ok(),
        std::env::var_os("RUST_ROLL_ALLOW_DB_SKIP").is_some(),
    );
    assert_safe_test_database(&url);
    url
}

/// The admin DSN of this process's private database.
///
/// Keep the existing Option signature for callers, but never return None:
/// this lets existing test-state consumers fail loudly instead of self-skipping.
fn admin_url() -> Option<String> {
    Some(process_admin_url())
}

/// Admin DSN for the database private to this test process.
///
/// `RUST_ROLL_TEST_DATABASE_URL` names the *base* database: it only hosts the
/// advisory locks that coordinate template builds. Each test process clones
/// its own database from a template holding the canonical schema and the
/// DML-only grants, so test processes (cargo-nextest runs one per test) never
/// share rows, schema edits or advisory locks. Within one process, tests still
/// serialize on [`DB_LOCK`] because they share that process's database.
pub fn process_admin_url() -> String {
    PROCESS_ADMIN_URL
        .get_or_init(|| {
            let base = required_test_admin_url();
            sweep_in_background(base.clone());
            // Callers may already be inside a runtime, which cannot block on
            // another future; run the one-time setup on its own thread.
            let url = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("process database setup runtime")
                    .block_on(create_process_database(&base))
            })
            .join()
            .unwrap_or_else(|_| panic!("creating this test process's database failed"));
            FRESH_PROCESS_CLONE.store(true, std::sync::atomic::Ordering::SeqCst);
            url
        })
        .clone()
}

/// Name of the database private to this test process.
pub fn process_database_name() -> String {
    let (_, database) = parse_target(&process_admin_url()).expect("process database URL");
    database
}

static PROCESS_ADMIN_URL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Marks a per-process database clone; the sweep drops stale ones.
const PROCESS_DB_MARKER: &str = "_ptest_";
/// Marks a per-schema template database.
const TEMPLATE_DB_MARKER: &str = "_tpl_";
/// Per-process clones older than this are leftovers of finished runs.
const STALE_PROCESS_DB_SECS: u64 = 2 * 60 * 60;
/// Clones of exited processes are reclaimed once at least this old.
const DEAD_OWNER_GRACE_SECS: u64 = 60;
/// Session advisory lock (on the base database) serializing template builds.
const TEMPLATE_BUILD_LOCK: i64 = 4_535_000_002;
/// Session advisory lock (on the base database) electing a single sweeper.
const SWEEP_LOCK: i64 = 4_535_000_003;
/// PostgreSQL's identifier limit; longer database names are silently truncated.
const MAX_DATABASE_NAME: usize = 63;
/// `object_in_use`: a database another session is connected to or cloning.
const OBJECT_IN_USE: &str = "55006";

/// Stable 64-bit FNV-1a, so every test binary agrees on the template name.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Template name for the current schema; a migration change selects a new one.
fn template_database_name(base: &str) -> String {
    let fingerprint = fnv1a(&(canonical_schema() + &provision_sql()));
    checked_database_name(format!("{base}{TEMPLATE_DB_MARKER}{fingerprint:016x}"))
}

/// Per-process clone name: base, marker, creation epoch seconds, pid.
fn process_database_name_for(base: &str, epoch_secs: u64, pid: u32) -> String {
    checked_database_name(format!("{base}{PROCESS_DB_MARKER}{epoch_secs}_{pid}"))
}

/// (creation epoch, creating pid) encoded in a per-process clone name.
fn process_database_owner(base: &str, name: &str) -> Option<(u64, u32)> {
    let rest = name.strip_prefix(base)?.strip_prefix(PROCESS_DB_MARKER)?;
    let mut parts = rest.split('_');
    let epoch = parts.next()?.parse().ok()?;
    let pid = parts.next()?.parse().ok()?;
    Some((epoch, pid))
}

/// Whether `pid` is a live process on this host. Without `/proc` (non-Linux)
/// every owner counts as alive, so only the age limit reclaims clones.
fn process_is_alive(pid: u32) -> bool {
    !std::path::Path::new("/proc/self").exists()
        || std::path::Path::new(&format!("/proc/{pid}")).exists()
}

fn checked_database_name(name: String) -> String {
    assert!(
        name.len() <= MAX_DATABASE_NAME
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
        "derived test database name {name:?} must be at most {MAX_DATABASE_NAME} lowercase \
         [a-z0-9_] characters; shorten the RUST_ROLL_TEST_DATABASE_URL database name"
    );
    name
}

/// Point a postgres URI at another database, keeping host, credentials and query.
fn url_with_database(url: &str, database: &str) -> String {
    let (main, query) = match url.split_once('?') {
        Some((main, query)) => (main, Some(query)),
        None => (url, None),
    };
    if let Some(query) = query {
        assert!(
            !query
                .split('&')
                .any(|pair| percent_decode(pair.split('=').next().unwrap_or_default()) == "dbname"),
            "a dbname= query override cannot be redirected to a per-process test database"
        );
    }
    let (scheme, rest) = main
        .split_once("://")
        .expect("test database URL must be a postgres:// URI");
    let authority = rest
        .split_once('/')
        .map_or(rest, |(authority, _)| authority);
    let mut out = format!("{scheme}://{authority}/{database}");
    if let Some(query) = query {
        out.push('?');
        out.push_str(query);
    }
    out
}

async fn connect_admin(url: &str) -> (tokio_postgres::Client, tokio::task::JoinHandle<()>) {
    assert_safe_test_database(url);
    let (client, connection) = tokio_postgres::connect(url, tokio_postgres::NoTls)
        .await
        .unwrap_or_else(|error| panic!("connect to test database: {error}"));
    let handle = tokio::spawn(async move {
        let _ = connection.await;
    });
    (client, handle)
}

fn is_object_in_use(error: &tokio_postgres::Error) -> bool {
    error.code().map(|code| code.code()) == Some(OBJECT_IN_USE)
}

/// Run database-level DDL, retrying while the target is briefly in use.
async fn execute_retrying_in_use(client: &tokio_postgres::Client, sql: &str) {
    for attempt in 1..=50_u64 {
        match client.batch_execute(sql).await {
            Ok(()) => return,
            Err(error) if is_object_in_use(&error) => {
                tokio::time::sleep(std::time::Duration::from_millis(20 * attempt.min(10))).await;
            }
            Err(error) => panic!("{sql}: {error:?}"),
        }
    }
    panic!("{sql}: database stayed in use");
}

/// Clone this process's database from the current schema template.
async fn create_process_database(base_url: &str) -> String {
    let (_, base) = parse_target(base_url).expect("test database URL");
    let template = template_database_name(&base);
    let (admin, _connection) = connect_admin(base_url).await;
    ensure_template(&admin, base_url, &template).await;

    let epoch_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after 1970")
        .as_secs();
    let name = process_database_name_for(&base, epoch_secs, std::process::id());
    execute_retrying_in_use(&admin, &format!("DROP DATABASE IF EXISTS \"{name}\"")).await;
    execute_retrying_in_use(
        &admin,
        &format!("CREATE DATABASE \"{name}\" TEMPLATE \"{template}\""),
    )
    .await;
    url_with_database(base_url, &name)
}

async fn database_exists(admin: &tokio_postgres::Client, name: &str) -> bool {
    !admin
        .query("SELECT 1 FROM pg_database WHERE datname = $1", &[&name])
        .await
        .expect("database probe")
        .is_empty()
}

/// Build the schema template once per schema version and sweep leftovers.
///
/// A template is built under another name and renamed into place, so its
/// existence means it is complete: the common path is one lock-free probe.
/// Nobody stays connected to a template, which is what lets every process
/// clone it concurrently.
async fn ensure_template(admin: &tokio_postgres::Client, base_url: &str, template: &str) {
    if !database_exists(admin, template).await {
        admin
            .execute("SELECT pg_advisory_lock($1)", &[&TEMPLATE_BUILD_LOCK])
            .await
            .expect("template build lock");
        if !database_exists(admin, template).await {
            build_template(admin, base_url, template).await;
        }
        admin
            .execute("SELECT pg_advisory_unlock($1)", &[&TEMPLATE_BUILD_LOCK])
            .await
            .expect("template build unlock");
    }
}

/// Reclaim leftover databases off the critical path, one sweeper at a time.
///
/// Runs on a detached thread: a test never waits for it, and a process that
/// exits mid-sweep just leaves the rest to the next sweeper.
fn sweep_in_background(base_url: String) {
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async move {
            let Ok((_, base)) = parse_target(&base_url) else {
                return;
            };
            let template = template_database_name(&base);
            let (admin, _connection) = connect_admin(&base_url).await;
            let Ok(row) = admin
                .query_one("SELECT pg_try_advisory_lock($1)", &[&SWEEP_LOCK])
                .await
            else {
                return;
            };
            if row.get::<_, bool>(0) {
                sweep_stale_databases(&admin, &base, &template).await;
            }
        });
    });
}

/// Load the canonical schema and grants into a fresh template. Caller holds
/// [`TEMPLATE_BUILD_LOCK`].
async fn build_template(admin: &tokio_postgres::Client, base_url: &str, template: &str) {
    let building = checked_database_name(format!("{template}_b"));
    execute_retrying_in_use(admin, &format!("DROP DATABASE IF EXISTS \"{building}\"")).await;
    execute_retrying_in_use(admin, &format!("CREATE DATABASE \"{building}\"")).await;
    let (client, connection) = connect_admin(&url_with_database(base_url, &building)).await;
    client
        .batch_execute(&canonical_schema())
        .await
        .unwrap_or_else(|error| panic!("load canonical schema into template: {error:?}"));
    client
        .batch_execute(&provision_sql())
        .await
        .unwrap_or_else(|error| panic!("provision template grants: {error:?}"));
    // Clones start in the post-reset state, so their first reset is free.
    truncate_public_tables(&client).await;
    drop(client);
    let _ = connection.await;
    execute_retrying_in_use(
        admin,
        &format!("ALTER DATABASE \"{building}\" RENAME TO \"{template}\""),
    )
    .await;
}

/// Drop old per-process clones and superseded templates nobody is using.
///
/// Statics never run destructors, so clones outlive their process. A database
/// still in use refuses the drop; that error is expected and ignored.
async fn sweep_stale_databases(admin: &tokio_postgres::Client, base: &str, template: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let Ok(rows) = admin
        .query(
            "SELECT datname FROM pg_database WHERE starts_with(datname, $1)",
            &[&base],
        )
        .await
    else {
        return;
    };
    for name in rows.iter().map(|row| row.get::<_, String>(0)) {
        let stale_clone = process_database_owner(base, &name).is_some_and(|(epoch, pid)| {
            let age = now.saturating_sub(epoch);
            // Tests and their local Postgres share a host, so a clone whose
            // creator has exited is reclaimable at once (after a grace period
            // covering pid reuse and clone-then-connect). Anything old enough
            // is reclaimed regardless, for clones made from another pid space.
            age > STALE_PROCESS_DB_SECS || (age > DEAD_OWNER_GRACE_SECS && !process_is_alive(pid))
        });
        let old_template = name
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with(TEMPLATE_DB_MARKER))
            && name != template
            && !name.ends_with("_b");
        if stale_clone || old_template {
            let _ = admin
                .batch_execute(&format!("DROP DATABASE IF EXISTS \"{name}\""))
                .await;
        }
    }
}

/// Rewrite a DSN to connect as the DML-only role.
///
/// Fails closed: a keyword/value DSN cannot be rewritten safely here, and URI
/// query parameters such as `?user=` override URI credentials in
/// `tokio-postgres`, so they are stripped rather than forwarded. Anything this
/// function cannot reason about is a panic, never a silent fall-back to admin.
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn restricted_url(admin: &str) -> String {
    let Some((scheme, rest)) = admin.split_once("://") else {
        panic!(
            "RUST_ROLL_TEST_DATABASE_URL must be a postgresql:// URI so the suite can be \
             restricted to the DML-only `{TEST_ROLE}` role; a keyword/value DSN cannot be \
             rewritten safely, and silently keeping admin rights would defeat the guard"
        );
    };
    let (before_query, query) = match rest.split_once('?') {
        Some((head, tail)) => (head, Some(tail)),
        None => (rest, None),
    };
    let (authority, path) = match before_query.split_once('/') {
        Some((host, database)) => (host, format!("/{database}")),
        None => (before_query, String::new()),
    };
    let host = authority
        .rsplit_once('@')
        .map(|(_, host)| host)
        .unwrap_or(authority);

    let mut url = format!("{scheme}://{TEST_ROLE}:{TEST_ROLE_PASSWORD}@{host}{path}");
    if let Some(query) = query {
        let kept: Vec<&str> = query
            .split('&')
            .filter(|pair| {
                // Percent-encoded keys (`%75ser`) are decoded by the driver, so
                // decode before comparing or they slip through unchecked.
                let key = percent_decode(pair.split('=').next().unwrap_or_default());
                !key.eq_ignore_ascii_case("user") && !key.eq_ignore_ascii_case("password")
            })
            .collect();
        if !kept.is_empty() {
            url.push('?');
            url.push_str(&kept.join("&"));
        }
    }
    url
}

/// Signing secret every canonical test state uses, so tests can mint tokens
/// that the mounted router accepts without restating the value.
pub const TEST_JWT_SECRET: &str = "synthetic-native-test";

/// Build an [`AppState`] for a test binary with the recording fake outbound
/// client forced in, and assert it is actually fake: a test-configured app
/// must never construct a real network client (#5339 guard).
pub fn test_app_state(config: crate::config::Config) -> AppState {
    let state = AppState::with_outbound(
        config,
        std::sync::Arc::new(crate::outbound::RecordingFakeOutbound::new()),
    )
    .expect("test app state");
    assert!(
        state.outbound.is_fake(),
        "test app state must use the recording fake outbound client"
    );
    state
}

/// [`test_app_state`] with a caller-selected pool recycling method.
pub fn test_app_state_with_recycling(
    config: crate::config::Config,
    recycling_method: deadpool_postgres::RecyclingMethod,
) -> AppState {
    let state = AppState::with_recycling_and_outbound(
        config,
        recycling_method,
        std::sync::Arc::new(crate::outbound::RecordingFakeOutbound::new()),
    )
    .expect("test app state");
    assert!(
        state.outbound.is_fake(),
        "test app state must use the recording fake outbound client"
    );
    state
}

fn state_from_url(url: &str, pool_size: usize) -> AppState {
    let config = crate::config::Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some(url.to_string()),
        "RUST_ROLL_JWT_SECRET" => Some(TEST_JWT_SECRET.into()),
        "RUST_ROLL_POOL_SIZE" => Some(pool_size.to_string()),
        _ => None,
    })
    .expect("canonical test config");
    test_app_state(config)
}

static ADMIN_STATE: tokio::sync::OnceCell<std::sync::Arc<AppState>> =
    tokio::sync::OnceCell::const_new();
static SCHEMA_READY: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();

/// Connections the admin pool needs: one is enough because every admin
/// operation runs exactly once per process, guarded by [`SCHEMA_READY`] and
/// [`PROVISIONED`], rather than once per test.
const ADMIN_POOL_SIZE: usize = 1;

/// Admin pool, used only to load the fixture and provision the test role.
async fn admin_state() -> Option<std::sync::Arc<AppState>> {
    let url = admin_url()?;
    let state = ADMIN_STATE
        .get_or_init(|| async move { std::sync::Arc::new(state_from_url(&url, ADMIN_POOL_SIZE)) })
        .await;
    Some(state.clone())
}

/// Apply the Alembic fixture once per process, however many tests start at once.
async fn ensure_canonical_schema() {
    SCHEMA_READY
        .get_or_init(|| async {
            if let Some(admin) = admin_state().await {
                ensure_schema(&admin).await;
            }
        })
        .await;
}

/// Role creation plus the DML-only grants, applied to whichever database the
/// connection points at. Idempotent; also baked into the per-schema template.
fn provision_sql() -> String {
    format!(
        "DO $$ BEGIN \
             IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{TEST_ROLE}') THEN \
                 CREATE ROLE {TEST_ROLE} LOGIN PASSWORD '{TEST_ROLE_PASSWORD}'; \
             END IF; \
         END $$; \
         REVOKE CREATE ON SCHEMA public FROM PUBLIC; \
         REVOKE CREATE ON SCHEMA public FROM {TEST_ROLE}; \
         GRANT USAGE ON SCHEMA public TO {TEST_ROLE}; \
         GRANT SELECT, INSERT, UPDATE, DELETE, TRUNCATE \
             ON ALL TABLES IN SCHEMA public TO {TEST_ROLE}; \
         GRANT USAGE, SELECT, UPDATE \
             ON ALL SEQUENCES IN SCHEMA public TO {TEST_ROLE}; \
         ALTER DEFAULT PRIVILEGES IN SCHEMA public \
             GRANT SELECT, INSERT, UPDATE, DELETE, TRUNCATE \
             ON TABLES TO {TEST_ROLE}; \
         ALTER DEFAULT PRIVILEGES IN SCHEMA public \
             GRANT USAGE, SELECT, UPDATE ON SEQUENCES TO {TEST_ROLE};"
    )
}

/// Ensure this process's clone exists with the canonical schema.
///
/// The role and its DML-only grants are baked into the template every clone
/// copies (see [`build_template`]), so nothing is re-granted per process.
async fn provision() {
    assert_safe_test_database(&required_test_admin_url());
    ensure_canonical_schema().await;
}

/// The DSN tests must use: the DML-only role, which cannot create schema.
pub async fn database_url() -> String {
    provision().await;
    restricted_url(&admin_url().expect("RUST_ROLL_TEST_DATABASE_URL is required"))
}

/// Reset the database to an empty canonical schema before one serialized test.
pub async fn reset(state: &AppState) {
    assert_safe_test_database(&required_test_admin_url());
    ensure_canonical_schema().await;
    if is_untouched_process_clone(state).await {
        return;
    }
    truncate_application_tables(state).await;
}

/// Whether `state` points at this process's clone and no test has reset it yet.
///
/// The template is truncated when built, so a fresh clone already is the reset
/// state; skipping that first truncate saves most of a DB test's setup under
/// cargo-nextest, where every test is a fresh process.
async fn is_untouched_process_clone(state: &AppState) -> bool {
    if !FRESH_PROCESS_CLONE.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    let connection = db::checkout(state).await.expect("reset connection");
    let current: String = connection
        .query_one("SELECT current_database()", &[])
        .await
        .expect("current database")
        .get(0);
    current == process_database_name()
        && FRESH_PROCESS_CLONE.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// Set once this process's clone exists; cleared by the first reset of it.
static FRESH_PROCESS_CLONE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Process-wide lock serializing the tests that share this process's database.
///
/// Every test process gets its own database (see [`process_admin_url`]), so
/// this only orders tests running as threads of one process (plain
/// `cargo test`). Under cargo-nextest each test is its own process and the lock
/// is uncontended. Tests take this lock, reset, seed and assert while holding
/// it, against one production-identical schema.
pub(crate) static DB_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Build the canonical test [`AppState`] and require a disposable database.
///
/// Existing Option-returning callers now panic with setup instructions when
/// RUST_ROLL_TEST_DATABASE_URL is missing instead of reporting a passing test.
pub async fn test_state(pool_size: usize) -> Option<std::sync::Arc<AppState>> {
    admin_url()?;
    let url = database_url().await;
    Some(std::sync::Arc::new(state_from_url(&url, pool_size)))
}

/// Lock and reset the canonical schema, returning the guard for the test body.
///
/// Hold the returned guard for the whole test; dropping it releases the next
/// test. This replaces the per-test `CREATE SCHEMA`/`CREATE TABLE` fixtures that
/// let production-only schema differences escape the suite (#4578).
pub async fn reset_for_test(state: &AppState) -> tokio::sync::MutexGuard<'static, ()> {
    let guard = DB_LOCK.lock().await;
    reset(state).await;
    guard
}

/// Test scaffolding: synthetic provider volume rosters.
///
/// The live ComicVine roster is an HTTP dependency, so a handler test that
/// needs a deterministic roster installs one here instead. `catalog_volume_roster`
/// returns the installed fixture for a matching external id before touching the
/// network. Entries are keyed by volume id, never globally toggled, so parallel
/// tests cannot leak a fixture into each other; tests must use unique volume
/// ids and clear the fixture when done. Nothing here runs unless a test calls
/// [`install_test_volume_roster`].
type TestVolumeRosterFixture = (serde_json::Value, Vec<serde_json::Value>);

static TEST_VOLUME_ROSTERS: std::sync::Mutex<
    Option<std::collections::HashMap<String, TestVolumeRosterFixture>>,
> = std::sync::Mutex::new(None);

/// Install a synthetic `(series_info, roster)` returned for `external_id`.
///
/// Overwrites any previous fixture for the same volume id.
pub fn install_test_volume_roster(
    external_id: &str,
    series: serde_json::Value,
    roster: Vec<serde_json::Value>,
) {
    let mut guard = TEST_VOLUME_ROSTERS
        .lock()
        .expect("test volume roster registry poisoned");
    guard
        .get_or_insert_with(std::collections::HashMap::new)
        .insert(external_id.to_owned(), (series, roster));
}

/// Remove the fixture for `external_id`, if any.
pub fn clear_test_volume_roster(external_id: &str) {
    let mut guard = TEST_VOLUME_ROSTERS
        .lock()
        .expect("test volume roster registry poisoned");
    if let Some(map) = guard.as_mut() {
        map.remove(external_id);
    }
}

/// Look up an installed fixture. `None` outside tests and when unset.
pub(crate) fn lookup_test_volume_roster(external_id: &str) -> Option<TestVolumeRosterFixture> {
    let guard = TEST_VOLUME_ROSTERS.lock().ok()?;
    guard.as_ref().and_then(|map| map.get(external_id).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_accepts_local_test_databases() {
        for url in [
            "postgresql://postgres:pw@127.0.0.1:5432/native_auth_test",
            "postgres://u:p@localhost/comic_pile_test",
            "postgresql://u:p@[::1]:5433/my_TEST_db",
            "postgresql://u@/native_test?host=/var/run/postgresql",
            "postgresql://u@%2Fvar%2Frun%2Fpostgresql/native_test",
        ] {
            assert_safe_test_database(url);
        }
    }

    #[test]
    fn guard_rejects_remote_hosts_and_non_test_names() {
        for url in [
            "postgresql://u:p@example.neon.tech/neondb",
            "postgresql://u:p@example.neon.tech/native_test",
            "postgresql://u:p@127.0.0.1:5432/neondb",
            "postgresql://u:p@localhost/postgres",
            "postgresql://u:p@localhost/native_test?host=example.neon.tech",
            "postgresql://u:p@localhost/neondb?dbname=prod",
            "postgresql://u:p@127.0.0.1.evil.example/native_test",
            "postgresql://u:p@localhost,example.neon.tech/native_test",
            "postgresql://u:p@evil.example/x@127.0.0.1/native_test",
            "postgresql:///native_test",
            "postgresql://u:p@localhost/native_test?%64bname=production",
            "postgresql://u:p@localhost/native_test?%68ost=example.neon.tech",
            "host=example.neon.tech dbname=native_test",
            "",
        ] {
            assert!(
                check_safe_test_database(url).is_err(),
                "guard must refuse {url:?}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "REFUSING to run destructive test setup")]
    fn guard_panics_for_remote_url_before_any_connection() {
        assert_safe_test_database("postgresql://u:p@example.neon.tech/neondb");
    }

    #[test]
    fn local_host_check_allows_server_level_database() {
        assert!(check_local_host("postgresql://postgres:pw@127.0.0.1:5432/postgres").is_ok());
        assert!(check_local_host("postgresql://u:p@example.neon.tech/postgres").is_err());
    }

    #[test]
    fn required_db_config_accepts_a_disposable_url() {
        assert_eq!(
            require_test_db_config(
                Some("postgresql://localhost/native_auth_test".into()),
                false
            ),
            "postgresql://localhost/native_auth_test"
        );
    }

    #[test]
    #[should_panic(expected = "RUST_ROLL_TEST_DATABASE_URL is required")]
    fn required_db_config_rejects_missing_database() {
        require_test_db_config(None, false);
    }

    #[test]
    #[should_panic(expected = "RUST_ROLL_ALLOW_DB_SKIP is forbidden")]
    fn required_db_config_rejects_any_skip_override() {
        require_test_db_config(Some("postgresql://localhost/native_auth_test".into()), true);
    }

    #[test]
    fn canonical_schema_fixture_is_available_in_test_checkout() {
        assert!(
            canonical_schema().contains("CREATE TABLE"),
            "the Alembic schema fixture must contain DDL"
        );
        // Both migration prefixes sort numerically: legacy `V<n>` history
        // stays below unversioned `U<epoch-seconds>` files.
        assert_eq!(migration_sort_key("V1__baseline.sql"), Some(1));
        assert_eq!(
            migration_sort_key("V24__reader_history_protection.sql"),
            Some(24)
        );
        assert_eq!(
            migration_sort_key("U1790000000__roll_tag_filters.sql"),
            Some(1_790_000_000)
        );
        assert_eq!(migration_sort_key("X1__unknown_prefix.sql"), None);
        assert_eq!(migration_sort_key("U__no_number.sql"), None);
    }

    /// The point of the DML-only role: PostgreSQL itself refuses persistent
    /// schema changes, so no linter has to guess at spellings.
    #[tokio::test]
    async fn the_test_role_cannot_create_persistent_schema() {
        let Some(state) = test_state(1).await else {
            return;
        };
        let _db = reset_for_test(&state).await;
        let connection = db::checkout(&state).await.expect("test connection");

        let error = connection
            .batch_execute("CREATE TABLE schema_guard_probe (id integer)")
            .await
            .expect_err("the DML-only role must not create persistent tables");
        assert_eq!(
            error.code(),
            Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE),
            "expected a privilege error, got {error:?}"
        );

        let error = connection
            .batch_execute("DROP TABLE threads")
            .await
            .expect_err("the DML-only role must not drop canonical tables");
        assert_eq!(
            error.code(),
            Some(&tokio_postgres::error::SqlState::INSUFFICIENT_PRIVILEGE),
            "expected a privilege error, got {error:?}"
        );

        // Session-local fixtures stay usable: `CREATE TEMP` needs TEMP on the
        // database, not CREATE on the schema.
        connection
            .batch_execute("CREATE TEMP TABLE schema_guard_temp (id integer)")
            .await
            .expect("temporary tables remain available to tests");
    }

    #[test]
    fn restricted_url_replaces_credentials_and_keeps_the_database() {
        assert_eq!(
            restricted_url("postgresql://postgres:secret@db.example:5432/native_test"),
            format!("postgresql://{TEST_ROLE}:{TEST_ROLE_PASSWORD}@db.example:5432/native_test")
        );
        assert_eq!(
            restricted_url("postgresql://db.example/native_test"),
            format!("postgresql://{TEST_ROLE}:{TEST_ROLE_PASSWORD}@db.example/native_test")
        );
    }

    #[test]
    fn restricted_url_drops_query_credentials_that_would_override_the_role() {
        let url = restricted_url(
            "postgresql://postgres:secret@db/native_test?user=postgres&password=secret&sslmode=disable",
        );
        assert_eq!(
            url,
            format!("postgresql://{TEST_ROLE}:{TEST_ROLE_PASSWORD}@db/native_test?sslmode=disable")
        );
    }

    #[test]
    fn restricted_url_drops_percent_encoded_query_credentials() {
        let url = restricted_url(
            "postgresql://postgres:secret@db/native_test?%75ser=postgres&%70assword=secret&sslmode=disable",
        );
        assert_eq!(
            url,
            format!("postgresql://{TEST_ROLE}:{TEST_ROLE_PASSWORD}@db/native_test?sslmode=disable")
        );
    }

    #[test]
    #[should_panic(expected = "must be a postgresql:// URI")]
    fn restricted_url_fails_closed_on_keyword_dsns() {
        restricted_url("host=db user=postgres password=secret dbname=native_test");
    }

    #[test]
    fn url_with_database_swaps_only_the_database() {
        assert_eq!(
            url_with_database(
                "postgresql://u:p@127.0.0.1:5432/native_auth_test",
                "other_test"
            ),
            "postgresql://u:p@127.0.0.1:5432/other_test"
        );
        assert_eq!(
            url_with_database(
                "postgres://localhost/native_auth_test?sslmode=disable",
                "x_test"
            ),
            "postgres://localhost/x_test?sslmode=disable"
        );
        assert_eq!(
            url_with_database("postgresql://localhost", "x_test"),
            "postgresql://localhost/x_test"
        );
    }

    #[test]
    #[should_panic(expected = "dbname= query override")]
    fn url_with_database_refuses_dbname_overrides() {
        url_with_database("postgresql://localhost/a_test?dbname=b_test", "c_test");
    }

    #[test]
    fn process_database_names_round_trip_their_epoch_and_stay_test_named() {
        let name = process_database_name_for("native_auth_test", 1_764_000_000, 4_194_304);
        assert_eq!(name, "native_auth_test_ptest_1764000000_4194304");
        assert!(check_safe_test_database(&format!("postgresql://localhost/{name}")).is_ok());
        assert_eq!(
            process_database_owner("native_auth_test", &name).map(|(epoch, _)| epoch),
            Some(1_764_000_000)
        );
        // A private database derived from a clone (issue_identity) is swept too.
        assert_eq!(
            process_database_owner("native_auth_test", &format!("{name}_ii"))
                .map(|(epoch, _)| epoch),
            Some(1_764_000_000)
        );
        assert_eq!(
            process_database_owner("native_auth_test", "native_auth_test").map(|(epoch, _)| epoch),
            None
        );
        let template = template_database_name("native_auth_test");
        assert_eq!(
            process_database_owner("native_auth_test", &template).map(|(epoch, _)| epoch),
            None
        );
    }

    #[test]
    #[should_panic(expected = "at most 63")]
    fn overlong_derived_database_names_fail_instead_of_truncating() {
        process_database_name_for(&"a_test".repeat(10), 1_764_000_000, 1);
    }

    #[test]
    fn this_process_is_alive() {
        assert!(process_is_alive(std::process::id()));
    }

    #[test]
    fn template_name_tracks_the_schema() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_ne!(fnv1a("CREATE TABLE a ()"), fnv1a("CREATE TABLE b ()"));
        let template = template_database_name("native_auth_test");
        assert!(template.starts_with("native_auth_test_tpl_"));
        assert_eq!(template, template_database_name("native_auth_test"));
    }
}
