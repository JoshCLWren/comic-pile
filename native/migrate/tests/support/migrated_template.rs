//! Fully-migrated template database cloning for migration tests that only
//! need the post-`run()` state.
//!
//! Mirrors the proven pattern in
//! `native/roll-service/src/test_support.rs` (`ensure_template`): build
//! under a staging name, rename into place so existence means complete,
//! probe lock-free on the common path, and serialize builders with a
//! session advisory lock. The template name carries an FNV-1a fingerprint
//! of every migration file, so a migration change selects a new template
//! and the sweep reclaims superseded ones. CI runs these tests under
//! nextest (one process per test), so the template is shared server-side
//! across processes rather than per-process: the first eligible test on a
//! server pays one full migration chain, later ones pay a clone.
//!
//! Nobody ever connects to the template itself, which is what lets many
//! processes clone it concurrently (`CREATE DATABASE ... TEMPLATE`
//! refuses a template with active connections). Clones are ordinary
//! scratch databases owned (and dropped) by the calling test.
//!
//! Classification rule: a test may use a migrated clone only when its use
//! of `run()` is unasserted setup for post-migration state. Tests that
//! assert what the runner applies/adopts/refuses from an empty, Alembic-
//! managed, partially migrated, or pre-upgrade-seeded database must keep
//! `Scratch::create()` (empty start): the fresh-install, Alembic-adoption,
//! already-refused, incremental-upgrade, late-landing, and raw-SQL
//! fixture tests are all in that group, as are this suite's restored-dump
//! databases, which must start empty to receive a dump.
//!
//! Fallback: `MIGRATE_TEST_NO_TEMPLATE` (any value other than `0`)
//! disables cloning, and any template/clone failure falls back to
//! creating an empty database and running the migrations there — the
//! pre-template per-test path — so a server that cannot clone still runs
//! the suite, just slower.

use comicpile_migrate::connect;
use std::path::PathBuf;
use std::sync::OnceLock;
use tokio_postgres::Client;

/// Session advisory lock (on the admin database) serializing template
/// builds. Distinct from the runner's lock in `comicpile-migrate`.
const TEMPLATE_BUILD_LOCK: i64 = 5_554_100_001;
/// Session advisory lock electing a single template sweeper.
const SWEEP_LOCK: i64 = 5_554_100_002;
/// PostgreSQL's identifier limit; longer names are silently truncated.
const MAX_DATABASE_NAME: usize = 63;
/// `object_in_use`: a database another session is connected to or cloning.
const OBJECT_IN_USE: &str = "55006";
/// Marks every database this module creates.
const TEMPLATE_MARKER: &str = "migrate_tpl_";

fn fnv1a(bytes: &[u8], hash: u64) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Template name for the current migration set; any migration change
/// selects a new template. Every test binary computes the same name from
/// the same files.
fn template_name() -> String {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|error| panic!("read migrations directory {}: {error}", dir.display()))
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sql"))
            .collect();
        paths.sort();
        let mut hash = 0xcbf2_9ce4_8422_2325;
        for path in paths {
            let file_name = path.file_name().unwrap().to_string_lossy();
            hash = fnv1a(file_name.as_bytes(), hash);
            let sql = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("read migration {}: {error}", path.display()));
            hash = fnv1a(&sql, hash);
        }
        let name = format!("{TEMPLATE_MARKER}{hash:016x}");
        assert!(
            name.len() <= MAX_DATABASE_NAME,
            "template database name {name:?} exceeds {MAX_DATABASE_NAME} bytes"
        );
        name
    })
    .clone()
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

fn template_disabled() -> bool {
    std::env::var("MIGRATE_TEST_NO_TEMPLATE")
        .is_ok_and(|value| !value.trim().is_empty() && value.trim() != "0")
}

fn check_name(name: &str) {
    assert!(
        name.len() <= MAX_DATABASE_NAME
            && name
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
        "scratch database name {name:?} must be at most {MAX_DATABASE_NAME} lowercase \
         [a-z0-9_] characters"
    );
}

fn is_object_in_use(error: &tokio_postgres::Error) -> bool {
    error.code().map(|code| code.code()) == Some(OBJECT_IN_USE)
}

/// Failure guard for a database that never becomes free; never a wait.
const IN_USE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

/// Run database-level DDL, retrying while the target is briefly in use
/// (mirrors `test_support::execute_retrying_in_use`).
async fn execute_retrying_in_use(client: &Client, sql: &str) -> Result<(), String> {
    let deadline = std::time::Instant::now() + IN_USE_DEADLINE;
    loop {
        match client.batch_execute(sql).await {
            Ok(()) => return Ok(()),
            Err(error) if is_object_in_use(&error) => {
                if std::time::Instant::now() >= deadline {
                    return Err(format!("{sql}: database stayed in use"));
                }
                tokio::task::yield_now().await;
            }
            Err(error) => return Err(format!("{sql}: {error}")),
        }
    }
}

async fn database_exists(admin: &Client, name: &str) -> Result<bool, String> {
    let rows = admin
        .query("SELECT 1 FROM pg_database WHERE datname = $1", &[&name])
        .await
        .map_err(|error| format!("probe database {name}: {error}"))?;
    Ok(!rows.is_empty())
}

/// Build the fully-migrated template once per migration set. Caller
/// holds [`TEMPLATE_BUILD_LOCK`]; existence of the final name means a
/// completed build (the rename is the last step).
async fn build_template(admin: &Client, admin_url: &str, template: &str) -> Result<(), String> {
    let building = format!("{template}_b");
    execute_retrying_in_use(admin, &format!("DROP DATABASE IF EXISTS \"{building}\"")).await?;
    execute_retrying_in_use(admin, &format!("CREATE DATABASE \"{building}\"")).await?;
    let mut staging = connect(&with_database(admin_url, &building))
        .await
        .map_err(|error| error.0)?;
    comicpile_migrate::run(&mut staging)
        .await
        .map_err(|error| error.0)?;
    // Checkpoint once here so clones copy stable files instead of each
    // paying to flush the template's WAL.
    staging
        .batch_execute("CHECKPOINT")
        .await
        .map_err(|error| format!("checkpoint template staging database: {error}"))?;
    drop(staging);
    // The connection task behind the dropped client may still be
    // unwinding; terminate any lingering backend so the rename (which
    // refuses connected databases) can proceed. Retried below regardless.
    let _ = admin
        .execute(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = $1 AND pid <> pg_backend_pid()",
            &[&building],
        )
        .await;
    execute_retrying_in_use(
        admin,
        &format!("ALTER DATABASE \"{building}\" RENAME TO \"{template}\""),
    )
    .await
}

async fn ensure_template(admin: &Client, admin_url: &str, template: &str) -> Result<(), String> {
    if database_exists(admin, template).await? {
        return Ok(());
    }
    admin
        .execute("SELECT pg_advisory_lock($1)", &[&TEMPLATE_BUILD_LOCK])
        .await
        .map_err(|error| format!("template build lock: {error}"))?;
    // Double-check under the lock: another process may have built the
    // template while this one waited.
    let result = match database_exists(admin, template).await {
        Ok(true) => Ok(()),
        Ok(false) => build_template(admin, admin_url, template).await,
        Err(error) => Err(error),
    };
    let _ = admin
        .execute("SELECT pg_advisory_unlock($1)", &[&TEMPLATE_BUILD_LOCK])
        .await;
    result
}

/// Reclaim superseded templates off the critical path, one sweeper at a
/// time. Statics never run destructors, so templates outlive their
/// creating process; a template another code version is cloning may be
/// dropped here, and that process's clone falls back to a fresh migrate.
fn sweep_in_background(admin_url: String) {
    static SWEPT: OnceLock<()> = OnceLock::new();
    let _ = SWEPT.get_or_init(|| {
        std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                let Ok(admin) = connect(&admin_url).await else {
                    return;
                };
                let Ok(row) = admin
                    .query_one("SELECT pg_try_advisory_lock($1)", &[&SWEEP_LOCK])
                    .await
                else {
                    return;
                };
                if !row.get::<_, bool>(0) {
                    return;
                }
                let template = template_name();
                let Ok(rows) = admin
                    .query(
                        "SELECT datname FROM pg_database WHERE starts_with(datname, $1)",
                        &[&TEMPLATE_MARKER],
                    )
                    .await
                else {
                    return;
                };
                for name in rows.iter().map(|row| row.get::<_, String>(0)) {
                    // Never sweep a staging (`_b`) database: its builder
                    // may be mid-migration (it cleans it up itself and
                    // renames on success).
                    if name != template && !name.ends_with("_b") {
                        check_name(&name);
                        let _ = admin
                            .batch_execute(&format!("DROP DATABASE IF EXISTS \"{name}\""))
                            .await;
                    }
                }
            });
        });
    });
}

async fn create_from_template(admin_url: &str, name: &str) -> Result<(), String> {
    let template = template_name();
    let admin = connect(admin_url).await.map_err(|error| error.0)?;
    ensure_template(&admin, admin_url, &template).await?;
    sweep_in_background(admin_url.to_string());
    execute_retrying_in_use(&admin, &format!("DROP DATABASE IF EXISTS \"{name}\"")).await?;
    execute_retrying_in_use(
        &admin,
        &format!("CREATE DATABASE \"{name}\" TEMPLATE \"{template}\""),
    )
    .await
}

async fn create_empty_and_migrate(admin_url: &str, name: &str) {
    let admin = connect(admin_url).await.expect("fallback admin connection");
    execute_retrying_in_use(&admin, &format!("DROP DATABASE IF EXISTS \"{name}\""))
        .await
        .expect("fallback drop of stale scratch database");
    admin
        .batch_execute(&format!("CREATE DATABASE {name}"))
        .await
        .expect("fallback scratch database creation");
    drop(admin);
    let mut client = connect(&with_database(admin_url, name))
        .await
        .expect("fallback scratch connection");
    comicpile_migrate::run(&mut client)
        .await
        .expect("fallback per-test migration");
}

/// Create scratch database `name`, fully migrated: cloned from the
/// shared template when available, otherwise created empty and migrated
/// per-test (the pre-template path). Callers must not `run()` again for
/// setup; a second `run()` remains valid (it is a no-op on a migrated
/// clone) where a test asserts that.
pub async fn create_migrated(admin_url: &str, name: &str) {
    check_name(name);
    if !template_disabled() {
        match create_from_template(admin_url, name).await {
            Ok(()) => return,
            Err(error) => {
                eprintln!(
                    "migrate template unavailable ({error}); falling back to per-test migration"
                );
            }
        }
    }
    create_empty_and_migrate(admin_url, name).await;
}
