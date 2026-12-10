//! Rust database migration runner backed by [refinery].
//!
//! The schema history starts at a baseline migration (`V1__baseline.sql`) that
//! reproduces the schema of Alembic revision [`BASELINE_SCHEMA_ALEMBIC_HEAD`].
//! A subsequent incremental migration (`V2__queue_exclusion_groups.sql`) advances
//! it to the current Alembic head [`BASELINE_ALEMBIC_HEAD`]. When [`run`] is called:
//!
//! * A database already managed by refinery: only pending migrations apply.
//! * An empty database: all migrations apply, and `alembic_version` is stamped
//!   with the current head so Alembic and Rust agree while both exist.
//! * A database managed by Alembic (production): when `alembic_version` is at
//!   the baseline schema head, V1 is adopted and V2 runs; when it is already at
//!   the queue-exclusion or merged head, both migrations are adopted without
//!   executing. Any other revision, or any unmanaged schema, is refused.
//!
//! Adoption uses refinery's own fake-target facility (`Target::FakeVersion`)
//! guarded by `alembic_version`, so the recorded checksums/names come from the
//! embedded migrations refinery will later verify. A session advisory lock
//! serializes concurrent runners.

use refinery::Target;
use std::fmt;
use tokio_postgres::Client;

mod embedded {
    use refinery::embed_migrations;
    embed_migrations!("migrations");
}

/// Alembic revision whose schema `V1__baseline.sql` reproduces.
///
/// `i5378deferred01` is an idempotent repair that widens two already-wide check
/// constraints; it changes no canonical schema, so the baseline still reproduces
/// it. The V2 queue-exclusion migration then brings the schema to the current head.
pub const BASELINE_SCHEMA_ALEMBIC_HEAD: &str = "c44050000002";

/// Schema-equivalent deferred-identity repair revision (#5378).
const DEFERRED_IDENTITY_REPAIR_HEAD: &str = "i5378deferred01";

/// Alembic head after the queue-exclusion schema migration (before the merge).
const QUEUE_EXCLUSION_HEAD: &str = "s54350000001";

/// Current Alembic head: the merge of the deferred repair and queue-exclusion heads.
pub const BASELINE_ALEMBIC_HEAD: &str = "m54i537800001";

/// Latest migration version covered by the current Alembic head stamp.
/// Migrations above this are Rust-only and must be applied, not adopted,
/// when adopting an Alembic-managed database at a supported head.
const ALEMBIC_COVERED_VERSION: i32 = 2;

/// Advisory-lock key serializing concurrent runners.
const MIGRATE_LOCK: i64 = 5_554_000_001;

/// Schema-qualified history table so migrations that clear `search_path`
/// (the baseline dump does) cannot hide refinery's bookkeeping table.
const MIGRATION_TABLE: &str = "public.refinery_schema_history";

/// Failure running migrations.
#[derive(Debug)]
pub struct MigrateError(pub String);

impl fmt::Display for MigrateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MigrateError {}

/// Describe the deepest `tokio-postgres` error reachable from `error`.
///
/// Refinery wraps per-migration failures as
/// `Kind::Connection(msg, Box<dyn Error>)`, and `tokio-postgres`'s Display for
/// a `Kind::Db` error is the literal `"db error"`: the real message (constraint
/// name, detail, hint) only exists behind `as_db_error()`, which the refinery
/// wrap discards (#6570). Walk the source chain so the message the operator
/// sees is the database's, not `db error`.
fn describe_db_error(error: &dyn std::error::Error) -> String {
    fn walk(error: &dyn std::error::Error) -> Option<String> {
        if let Some(db) = error.downcast_ref::<tokio_postgres::Error>() {
            return match db.as_db_error() {
                Some(db) => Some(format!(
                    "{}: {} (SQLSTATE {})",
                    db.message(),
                    db.details().unwrap_or("-"),
                    db.code().map(|code| code.code()).unwrap_or("-")
                )),
                None => Some(format!("database error: {db}")),
            };
        }
        let mut source = error.source();
        while let Some(current) = source {
            if let Some(db) = current.downcast_ref::<tokio_postgres::Error>() {
                return match db.as_db_error() {
                    Some(db) => Some(format!(
                        "{}: {} (SQLSTATE {})",
                        db.message(),
                        db.details().unwrap_or("-"),
                        db.code().map(|code| code.code()).unwrap_or("-")
                    )),
                    None => Some(format!("database error: {db}")),
                };
            }
            source = current.source();
        }
        None
    }

    match walk(error) {
        Some(description) => description,
        None => format!("database error: {error}"),
    }
}

impl From<tokio_postgres::Error> for MigrateError {
    fn from(error: tokio_postgres::Error) -> Self {
        match error.as_db_error() {
            Some(db) => MigrateError(format!("database error: {}", db.message())),
            None => MigrateError(format!("database error: {error}")),
        }
    }
}

impl From<refinery::Error> for MigrateError {
    fn from(error: refinery::Error) -> Self {
        match error.kind() {
            refinery::error::Kind::Connection(msg, cause) => {
                MigrateError(format!("migration error: {msg}: {}", describe_db_error(cause.as_ref())))
            }
            _ => MigrateError(format!("migration error: {error}")),
        }
    }
}

/// What a [`run`] did.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// Versions whose SQL was executed.
    pub applied: Vec<i32>,
    /// Versions recorded as applied without executing (Alembic adoption).
    pub adopted: Vec<i32>,
}

#[derive(Debug, PartialEq, Eq)]
enum AlembicState {
    /// `alembic_version` is at the merged head (or the queue-exclusion head):
    /// both migrations are already reflected in the schema.
    CurrentHead,
    /// `alembic_version` is at the baseline schema head (or its no-op deferred
    /// repair): only V1 is reflected; V2 must still run.
    BaselineHead,
    /// `alembic_version` exists but has no revision row.
    Empty,
    /// `alembic_version` contains other revisions.
    Other(Vec<String>),
}

/// Connect, using TLS when the URL's `sslmode` asks for it.
pub async fn connect(url: &str) -> Result<Client, MigrateError> {
    let config: tokio_postgres::Config = url
        .parse()
        .map_err(|e| MigrateError(format!("invalid database URL: {e}")))?;
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| MigrateError(format!("TLS initialisation failed: {e}")))?;
    let (client, connection) = config
        .connect(postgres_native_tls::MakeTlsConnector::new(tls))
        .await?;
    tokio::spawn(connection);
    Ok(client)
}

fn runner() -> refinery::Runner {
    let mut runner = embedded::migrations::runner();
    runner.set_migration_table_name(MIGRATION_TABLE);
    let mut migrations = runner.get_migrations().clone();
    migrations.sort_by_key(refinery::Migration::version);
    let mut sorted = refinery::Runner::new(&migrations);
    sorted.set_migration_table_name(MIGRATION_TABLE);
    sorted
}

/// Versions of every embedded migration, in application order.
///
/// Tests use this instead of hard-coded version lists so a branch that has not
/// yet merged newer migrations and the PR merge ref (which has) both assert the
/// same truth: all migrations this binary knows about are accounted for.
pub fn embedded_versions() -> Vec<i32> {
    let mut versions: Vec<i32> = runner()
        .get_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect();
    // `embed_migrations!` lists files in filename order, so a two-digit version
    // such as V10 sorts before V1. Refinery applies migrations by numeric
    // version, so report them in the same order the runner actually uses.
    versions.sort_unstable();
    versions
}

/// Bring the database to the latest migration. See the module docs.
pub async fn run(client: &mut Client) -> Result<Report, MigrateError> {
    apply_session_timeouts(client).await?;
    client
        .execute("SELECT pg_advisory_lock($1)", &[&MIGRATE_LOCK])
        .await?;
    let result = run_locked(client).await;
    let unlock = client
        .execute("SELECT pg_advisory_unlock($1)", &[&MIGRATE_LOCK])
        .await;
    // The baseline carries session-level settings (empty search_path, ...).
    client.batch_execute("RESET ALL").await?;
    match result {
        Err(e) => {
            let _ = unlock;
            Err(e)
        }
        Ok(report) => {
            unlock?;
            Ok(report)
        }
    }
}

/// Apply optional session timeouts for non-blocking migration runs.
///
/// `MIGRATE_LOCK_TIMEOUT` bounds waits for locks (including the advisory lock),
/// and `MIGRATE_STATEMENT_TIMEOUT` bounds statement execution. Missing values
/// leave the server defaults in effect.
pub async fn apply_session_timeouts(client: &Client) -> Result<(), MigrateError> {
    for (name, env_name) in [
        ("lock_timeout", "MIGRATE_LOCK_TIMEOUT"),
        ("statement_timeout", "MIGRATE_STATEMENT_TIMEOUT"),
    ] {
        let Some(value) = std::env::var(env_name)
            .ok()
            .filter(|v| !v.trim().is_empty())
        else {
            continue;
        };
        client
            .execute("SELECT set_config($1, $2, false)", &[&name, &value])
            .await
            .map_err(|error| {
                MigrateError(format!("failed to set {name} from {env_name}: {error}"))
            })?;
    }
    Ok(())
}

async fn run_locked(client: &mut Client) -> Result<Report, MigrateError> {
    let mut report = Report {
        applied: Vec::new(),
        adopted: Vec::new(),
    };

    let alembic_state = alembic_state(client).await?;
    let baseline_recorded = refinery_has_baseline(client).await?;

    match &alembic_state {
        Some(AlembicState::CurrentHead) | Some(AlembicState::BaselineHead) | None => {}
        Some(AlembicState::Empty) if baseline_recorded => {
            // A verified refinery-managed baseline with an empty alembic_version
            // row means a previous run applied/stamped history but failed before
            // writing the Alembic revision; repair it below.
        }
        Some(AlembicState::Empty) => {
            return Err(MigrateError(
                "alembic_version is empty, expected a supported head; \
                 run Alembic to a supported head before switching to the Rust runner"
                    .to_string(),
            ));
        }
        Some(AlembicState::Other(revisions)) => {
            return Err(MigrateError(format!(
                "alembic_version is {revisions:?}, expected a supported head; \
                 run Alembic to a supported head before switching to the Rust runner"
            )));
        }
    }

    if !baseline_recorded {
        match alembic_state {
            Some(AlembicState::CurrentHead) => {
                // Alembic at the queue-exclusion/merged head already has schemas
                // through ALEMBIC_COVERED_VERSION: adopt those without executing.
                // Rust-only migrations above that head are applied below.
                runner()
                    .set_target(Target::FakeVersion(ALEMBIC_COVERED_VERSION))
                    .run_async(client)
                    .await?;
                report.adopted.extend(1..=ALEMBIC_COVERED_VERSION);
            }
            Some(AlembicState::BaselineHead) => {
                // Alembic at the baseline schema head already has the V1 schema:
                // adopt V1, then apply the pending V2 migration below.
                runner()
                    .set_target(Target::FakeVersion(1))
                    .run_async(client)
                    .await?;
                report.adopted.push(1);
            }
            _ => ensure_empty_or_refinery_managed(client).await?,
        }
    }

    let outcome = runner().run_async(client).await?;
    report
        .applied
        .extend(outcome.applied_migrations().iter().map(|m| m.version()));

    if report.applied.is_empty() && report.adopted.is_empty() {
        if let Some(revisions) = alembic_revisions(client).await? {
            if revisions.as_slice() == [BASELINE_ALEMBIC_HEAD] {
                // Nothing is pending and the Alembic stamp is already current.
                // Skip the idempotent repair/stamp writes so a no-op run does not
                // take schema locks or block live requests.
                return Ok(report);
            }
        }
    }

    ensure_deferred_identity_status(client).await?;
    ensure_alembic_stamp(client).await?;
    Ok(report)
}

/// Return whether applying migrations would change the database.
///
/// This is a best-effort, fail-closed check for deploy automation: it reports
/// `true` when pending migrations or bookkeeping repairs are required, and
/// returns an error when the database state cannot be determined safely.
pub async fn needs_work(client: &mut Client) -> Result<bool, MigrateError> {
    apply_session_timeouts(client).await?;
    let alembic_state = alembic_state(client).await?;
    let baseline_recorded = refinery_has_baseline(client).await?;

    match &alembic_state {
        Some(AlembicState::CurrentHead) | Some(AlembicState::BaselineHead) | None => {}
        Some(AlembicState::Empty) if baseline_recorded => {}
        Some(AlembicState::Empty) => {
            return Err(MigrateError(
                "alembic_version is empty, expected a supported head; \
                 run Alembic to a supported head before switching to the Rust runner"
                    .to_string(),
            ));
        }
        Some(AlembicState::Other(revisions)) => {
            return Err(MigrateError(format!(
                "alembic_version is {revisions:?}, expected a supported head; \
                 run Alembic to a supported head before switching to the Rust runner"
            )));
        }
    }

    if !baseline_recorded {
        return match alembic_state {
            Some(AlembicState::CurrentHead) | Some(AlembicState::BaselineHead) | None => Ok(true),
            Some(AlembicState::Empty) => Err(MigrateError(
                "alembic_version is empty, expected a supported head; \
                 run Alembic to a supported head before switching to the Rust runner"
                    .to_string(),
            )),
            Some(AlembicState::Other(_)) => unreachable!("handled above"),
        };
    }

    // Validate recorded history exactly as `up` would (refinery aborts on
    // divergent or unknown applied migrations). Without this, `plan` could
    // report "no work" for tampered history and the deploy would skip `up`.
    let embedded = runner().get_migrations().clone();
    let recorded = runner().get_applied_migrations_async(client).await?;
    for applied in &recorded {
        match embedded.iter().find(|m| m.version() == applied.version()) {
            None => {
                return Err(MigrateError(format!(
                    "applied migration V{} ({}) is missing from this binary; \
                     refusing to plan against unknown history",
                    applied.version(),
                    applied.name()
                )));
            }
            Some(known)
                if known.name() != applied.name() || known.checksum() != applied.checksum() =>
            {
                return Err(MigrateError(format!(
                    "applied migration V{} ({}) is divergent: recorded name/checksum \
                     differ from the embedded migration",
                    applied.version(),
                    applied.name()
                )));
            }
            Some(_) => {}
        }
    }
    let applied: std::collections::BTreeSet<i32> = recorded.iter().map(|m| m.version()).collect();
    let pending = embedded.iter().any(|m| !applied.contains(&m.version()));
    if pending {
        return Ok(true);
    }

    Ok(alembic_revisions(client).await?.as_deref() != Some(&[BASELINE_ALEMBIC_HEAD.to_string()]))
}

async fn alembic_state(client: &Client) -> Result<Option<AlembicState>, MigrateError> {
    let Some(revisions) = alembic_revisions(client).await? else {
        return Ok(None);
    };
    Ok(Some(match revisions.as_slice() {
        [only] if only == BASELINE_ALEMBIC_HEAD || only == QUEUE_EXCLUSION_HEAD => {
            AlembicState::CurrentHead
        }
        [only] if only == BASELINE_SCHEMA_ALEMBIC_HEAD || only == DEFERRED_IDENTITY_REPAIR_HEAD => {
            AlembicState::BaselineHead
        }
        [] => AlembicState::Empty,
        _ => AlembicState::Other(revisions),
    }))
}

async fn alembic_revisions(client: &Client) -> Result<Option<Vec<String>>, MigrateError> {
    let has_alembic: bool = client
        .query_one(
            "SELECT to_regclass('public.alembic_version') IS NOT NULL",
            &[],
        )
        .await?
        .get(0);
    if !has_alembic {
        return Ok(None);
    }
    let revisions = client
        .query("SELECT version_num FROM public.alembic_version", &[])
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    Ok(Some(revisions))
}

async fn refinery_has_baseline(client: &Client) -> Result<bool, MigrateError> {
    let has_refinery: bool = client
        .query_one(
            "SELECT to_regclass('public.refinery_schema_history') IS NOT NULL",
            &[],
        )
        .await?
        .get(0);
    if !has_refinery {
        return Ok(false);
    }
    Ok(client
        .query_opt(
            "SELECT 1 FROM public.refinery_schema_history WHERE version = 1",
            &[],
        )
        .await?
        .is_some())
}

/// Refuse to baseline a database that has tables but is not managed by
/// Alembic or by this runner's refinery history.
async fn ensure_empty_or_refinery_managed(client: &Client) -> Result<(), MigrateError> {
    let tables: i64 = client
        .query_one(
            "SELECT count(*) FROM pg_tables \
             WHERE schemaname = 'public' AND tablename <> 'refinery_schema_history'",
            &[],
        )
        .await?
        .get(0);
    if tables > 0 {
        return Err(MigrateError(
            "public schema has tables but no alembic_version; refusing to baseline an unmanaged database"
                .into(),
        ));
    }
    Ok(())
}

/// Repair external-identity status checks to allow `deferred` (#5378).
///
/// Databases stamped at the baseline Alembic head may have stale check
/// constraints that predate the deferred-status repair. The current merged
/// Rust/Alembic head includes that repair, so upgrades apply it idempotently
/// before stamping the current head.
async fn ensure_deferred_identity_status(client: &Client) -> Result<(), MigrateError> {
    client
        .batch_execute(
            "DO $$\n\
             BEGIN\n\
               IF EXISTS (\n\
                 SELECT 1 FROM information_schema.tables\n\
                 WHERE table_schema = 'public' AND table_name = 'issue_external_identity_mappings'\n\
               ) THEN\n\
                 ALTER TABLE public.issue_external_identity_mappings\n\
                   DROP CONSTRAINT IF EXISTS ck_issue_external_identity_status;\n\
                 ALTER TABLE public.issue_external_identity_mappings\n\
                   ADD CONSTRAINT ck_issue_external_identity_status\n\
                   CHECK (status IN ('unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'));\n\
               END IF;\n\
               IF EXISTS (\n\
                 SELECT 1 FROM information_schema.tables\n\
                 WHERE table_schema = 'public' AND table_name = 'thread_external_series_mappings'\n\
               ) THEN\n\
                 ALTER TABLE public.thread_external_series_mappings\n\
                   DROP CONSTRAINT IF EXISTS ck_thread_external_series_status;\n\
                 ALTER TABLE public.thread_external_series_mappings\n\
                   ADD CONSTRAINT ck_thread_external_series_status\n\
                   CHECK (status IN ('unresolved', 'candidate', 'confirmed', 'rejected', 'deferred'));\n\
               END IF;\n\
             END\n\
             $$;",
        )
        .await?;
    Ok(())
}

/// Keep Alembic's bookkeeping truthful while both tools exist.
///
/// Replace the revision row so an older head (for example `c44050000002`) is
/// moved forward to the current head, rather than leaving the stale stamp in
/// place via `ON CONFLICT DO NOTHING`.
async fn ensure_alembic_stamp(client: &Client) -> Result<(), MigrateError> {
    let has_alembic: bool = client
        .query_one(
            "SELECT to_regclass('public.alembic_version') IS NOT NULL",
            &[],
        )
        .await?
        .get(0);
    if !has_alembic {
        client
            .batch_execute(
                "CREATE TABLE public.alembic_version (version_num character varying(32) NOT NULL)",
            )
            .await?;
    }
    client
        .execute("DELETE FROM public.alembic_version", &[])
        .await?;
    client
        .execute(
            "INSERT INTO public.alembic_version (version_num) VALUES ($1)",
            &[&BASELINE_ALEMBIC_HEAD],
        )
        .await?;
    Ok(())
}
