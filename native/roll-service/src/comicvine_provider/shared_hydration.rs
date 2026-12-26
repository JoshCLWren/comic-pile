//! Persist a provider refresh without invalidating another reader's graph.

use super::{cached_has_credits, classify_lookup, log_provider_failure, preserve_cached_credits};
use super::{MetadataHydration, MetadataHydrationOutcome as Outcome, ProviderFailure};
use crate::{
    auth::AuthenticatedUser, db, reading_graph::write_guard::shared_catalog::SharedIssueReaders,
    AppState,
};
use serde_json::Value;
use tracing::Instrument;

pub(crate) struct Target {
    pub(crate) user_id: i32,
    pub(crate) issue_id: i32,
    pub(crate) identity_id: i32,
    pub(crate) external_id: String,
}

pub(crate) async fn persist(
    state: &AppState,
    target: Target,
    normalized: (Value, bool, Option<String>, Option<String>),
) -> MetadataHydration {
    let Target {
        user_id,
        issue_id,
        identity_id,
        external_id,
    } = target;
    let (mut patch, has, url, updated) = normalized;
    let mut write_conn = match db::checkout(state).await {
        Ok(c) => c,
        Err(_) => return MetadataHydration::of(Outcome::PersistFailed),
    };
    let tx = match write_conn
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
    {
        Ok(tx) => tx,
        Err(err) => {
            log_provider_failure("inline_identity_persist", ProviderFailure::PersistFailed);
            tracing::debug!(
                error_kind = crate::error_kind(&err),
                "inline identity persist transaction failed"
            );
            return MetadataHydration::of(Outcome::PersistFailed);
        }
    };
    let external_ids = [external_id.clone()];
    let shared = match SharedIssueReaders::lock(
        &tx,
        AuthenticatedUser::from_id(user_id),
        "comicvine",
        &external_ids,
    )
    .await
    {
        Ok(shared) => shared,
        Err(_) => return MetadataHydration::of(Outcome::PersistFailed),
    };
    // metadata-json-archive-read: merge cached credits against the current archive under its row lock,
    // and recheck the still-confirmed mapping. A late result for identity A
    // cannot be written after a remap to B, and a concurrent metadata write
    // cannot be clobbered by the snapshot captured before the provider call.
    let current_metadata = match classify_lookup(
        tx.query_opt(
            "SELECT e.metadata_json::text
             FROM external_identities e
             WHERE e.id = $1
               AND e.provider = 'comicvine'
               AND e.entity_type = 'issue'
               AND EXISTS (
                   SELECT 1 FROM issue_external_identity_mappings m
                   WHERE m.issue_id = $2
                     AND m.external_identity_id = e.id
                     AND m.status = 'confirmed'
               )
             FOR UPDATE OF e",
            &[&identity_id, &issue_id],
        )
        .await,
    ) {
        Ok(Some(row)) => row
            .get::<_, Option<String>>(0)
            .and_then(|text| serde_json::from_str::<Value>(&text).ok()),
        Ok(None) => return MetadataHydration::of(Outcome::NotConfirmed),
        Err(failure) => {
            log_provider_failure("inline_identity_lookup", failure);
            return MetadataHydration::from(&failure);
        }
    };
    let before = match shared.snapshot(&tx, None).await {
        Ok(before) => before,
        Err(_) => return MetadataHydration::of(Outcome::PersistFailed),
    };
    // A sparser fresh roster must never erase credits that are in the row
    // right now, whether they are normalized or only in the raw payload.
    if !has {
        preserve_cached_credits(&mut patch, current_metadata.as_ref());
    }
    // Derive the outcome from the same predicate used for cache reuse and
    // freshness, so raw-only legacy credits count as retained credits.
    let no_credits = !cached_has_credits(&patch);
    let Ok(json_patch) = serde_json::to_string(&patch) else {
        log_provider_failure(
            "inline_identity_hydration_serialize",
            ProviderFailure::InvalidResponse,
        );
        return MetadataHydration::of(Outcome::InvalidResponse);
    };
    let updated_rows = match tx
        .execute(
            "UPDATE external_identities e
             SET metadata_json = (COALESCE(e.metadata_json::jsonb, '{}'::jsonb)
                                  || ($2::text)::jsonb)::json,
                 external_url = COALESCE($3, e.external_url),
                 provider_updated_at = COALESCE(($4::text)::timestamptz, e.provider_updated_at),
                 updated_at = now()
             WHERE e.id = $1 AND e.provider = 'comicvine' AND e.entity_type = 'issue'
               AND EXISTS (
                   SELECT 1 FROM issue_external_identity_mappings m
                   WHERE m.issue_id = $5 AND m.external_identity_id = e.id
                     AND m.status = 'confirmed')",
            &[&identity_id, &json_patch, &url, &updated, &issue_id],
        )
        .await
    {
        Ok(rows) => rows,
        Err(err) => {
            log_persist_error(&external_id, "inline_identity_persist", &err);
            return MetadataHydration::of(Outcome::PersistFailed);
        }
    };
    // The span puts the ComicVine id on every line logged inside the guard,
    // so a database failure there logs its SQLSTATE and constraint with the
    // id where it is raised (#8012).
    let guard_span = tracing::warn_span!("inline_identity_graph_guard", comicvine_id = %external_id);
    if let Err(error) = shared.validate(&tx, before).instrument(guard_span).await {
        let refused =
            crate::reading_graph::write_guard::shared_catalog::is_deliberate_refusal(&error);
        // A refusal is a domain decision, so it has no SQLSTATE: log its stable
        // code (the HTTP status, 409) and reason in one line, in place of the
        // bare "persist failed" line. A database failure inside the validate
        // step logs its SQLSTATE and constraint where it is raised, inside
        // the span above; this line adds the outcome (#8012).
        tracing::warn!(
            comicvine_id = %external_id,
            context = "inline_identity_graph_guard",
            refused,
            error_code = error.status().as_u16(),
            error_kind = crate::error_kind(&error),
            error_detail = %error.detail(),
            "inline identity graph guard did not accept the persist"
        );
        return MetadataHydration {
            outcome: Outcome::PersistFailed,
            retry_after_seconds: None,
            provider_status: None,
            refused,
        };
    }
    if let Err(err) = tx.commit().await {
        log_persist_error(&external_id, "inline_identity_persist_commit", &err);
        return MetadataHydration::of(Outcome::PersistFailed);
    }
    if updated_rows == 0 {
        return MetadataHydration::of(Outcome::NotConfirmed);
    }
    MetadataHydration::of(if no_credits {
        Outcome::NoCredits
    } else {
        Outcome::Complete
    })
}

/// Log a failed shared metadata write with its ComicVine id and the database
/// error code (#8012). Only the SQLSTATE and the constraint name are logged,
/// never the server message, SQL text or bind values.
fn log_persist_error(external_id: &str, context: &'static str, error: &tokio_postgres::Error) {
    let db_error = error.as_db_error();
    tracing::warn!(
        comicvine_failure = ProviderFailure::PersistFailed.code(),
        comicvine_id = %external_id,
        context,
        sqlstate = db_error.map_or("none", |e| e.code().code()),
        constraint = db_error.and_then(|e| e.constraint()).unwrap_or("none"),
        closed = error.is_closed(),
        "comicvine provider metadata persist failed"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading_graph::write_guard::shared_catalog::test_fixtures;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn a_provider_refresh_rolls_back_shared_metadata_on_another_readers_cycle() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.unwrap();
        test_fixtures::seed_cross_reader_volume_cycle(&conn).await;
        conn.execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id,external_identity_id,status,confidence,created_at,updated_at,evidence_json)
             VALUES (201,111,'confirmed',1.0,NOW(),NOW(),'{}'::json)",
            &[],
        )
        .await
        .unwrap();
        let target = || Target {
            user_id: 2,
            issue_id: 201,
            identity_id: 111,
            external_id: "2021".into(),
        };
        let patch = || {
            (
                serde_json::json!({"volume": {"id": 9002}}),
                false,
                None,
                None,
            )
        };
        let stored_volume = "SELECT metadata_json #>> '{volume,id}' FROM external_identities
                             WHERE id = 111";

        let rejected = persist(&state, target(), patch()).await;
        assert_eq!(rejected.outcome, Outcome::PersistFailed);
        let volume: String = conn.query_one(stored_volume, &[]).await.unwrap().get(0);
        assert_eq!(volume, "9001", "the shared metadata write must roll back");

        conn.execute(
            "DELETE FROM dependencies WHERE source_issue_id = 102 AND target_issue_id = 101",
            &[],
        )
        .await
        .unwrap();
        let applied = persist(&state, target(), patch()).await;
        assert_eq!(applied.outcome, Outcome::NoCredits);
        let volume: String = conn.query_one(stored_volume, &[]).await.unwrap().get(0);
        assert_eq!(volume, "9002");
    }

    /// Thread-local log capture so the persisted refusal can be asserted on
    /// the actual emitted lines without leaking payload data.
    #[derive(Clone, Default)]
    struct LogBuffer(Arc<Mutex<Vec<u8>>>);

    impl LogBuffer {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).expect("log lines are utf8")
        }
    }

    impl std::io::Write for LogBuffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn capture_logs() -> (LogBuffer, tracing::subscriber::DefaultGuard) {
        let buffer = LogBuffer::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buffer.clone())
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .finish();
        (buffer.clone(), tracing::subscriber::set_default(subscriber))
    }

    /// #8012: a graph-guard refusal logs the ComicVine id and error details,
    /// is marked refused, and rolls back the shared metadata write.
    #[tokio::test]
    async fn graph_guard_refusal_logs_comicvine_id_and_is_refused() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.unwrap();
        test_fixtures::seed_cross_reader_volume_cycle(&conn).await;
        conn.execute(
            "INSERT INTO issue_external_identity_mappings
                (issue_id,external_identity_id,status,confidence,created_at,updated_at,evidence_json)
             VALUES (201,111,'confirmed',1.0,NOW(),NOW(),'{}'::json)",
            &[],
        )
        .await
        .unwrap();
        let target = Target {
            user_id: 2,
            issue_id: 201,
            identity_id: 111,
            external_id: "2021".into(),
        };
        let patch = (
            serde_json::json!({"volume": {"id": 9002}}),
            false,
            None,
            None,
        );

        let (logs, _log_guard) = capture_logs();
        let rejected = persist(&state, target, patch).await;
        drop(_log_guard);
        let logged = logs.text();

        assert_eq!(rejected.outcome, Outcome::PersistFailed);
        assert!(
            rejected.refused,
            "graph-guard refusal must be marked refused"
        );
        assert!(
            logged.contains("comicvine_id=2021"),
            "log must name the ComicVine id: {logged}"
        );
        assert!(
            logged.contains("inline_identity_graph_guard"),
            "log must name the guard context: {logged}"
        );
        assert!(
            logged.contains("error_code=409"),
            "log must include the refusal status code: {logged}"
        );
        assert!(
            logged.contains("error_detail"),
            "log must include the error detail: {logged}"
        );
        assert!(
            logged.contains("another reading graph unsafe"),
            "log must include the guard's refusal reason: {logged}"
        );
        let volume: String = conn
            .query_one(
                "SELECT metadata_json #>> '{volume,id}' FROM external_identities WHERE id = 111",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(volume, "9001", "the shared metadata write must roll back");
    }

    /// #8012: a real database failure inside the graph guard logs the
    /// ComicVine id with its SQLSTATE and constraint, and stays retryable.
    #[tokio::test]
    async fn graph_guard_database_failure_logs_comicvine_id_sqlstate_and_constraint() {
        let state = crate::test_support::test_state(2)
            .await
            .expect("disposable PostgreSQL");
        let _guard = crate::test_support::reset_for_test(&state).await;
        let conn = db::checkout(&state).await.unwrap();
        test_fixtures::seed_cross_reader_volume_cycle(&conn).await;
        // Remove the cycle so the guard reaches its blocked-flag write, then
        // make that write fail in the database with a known code and name.
        // The trigger lives in this test process's private database.
        conn.batch_execute(
            "DELETE FROM dependencies WHERE source_issue_id = 102 AND target_issue_id = 101;
             INSERT INTO issue_external_identity_mappings
                (issue_id,external_identity_id,status,confidence,created_at,updated_at,evidence_json)
             VALUES (201,111,'confirmed',1.0,NOW(),NOW(),'{}'::json);",
        )
        .await
        .unwrap();
        let admin = crate::test_support::admin_state().await.expect("admin pool");
        let admin = db::checkout(&admin).await.unwrap();
        admin
            .batch_execute(
            "CREATE FUNCTION fail_8012_guard_write() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN
                 RAISE EXCEPTION 'forced guard failure'
                     USING ERRCODE = '23514', CONSTRAINT = 'threads_8012_forced_check';
             END $$;
             CREATE TRIGGER fail_8012_guard_write BEFORE UPDATE ON threads
                 FOR EACH STATEMENT EXECUTE FUNCTION fail_8012_guard_write();",
        )
        .await
        .unwrap();
        let target = Target {
            user_id: 2,
            issue_id: 201,
            identity_id: 111,
            external_id: "2021".into(),
        };
        let patch = (
            serde_json::json!({"volume": {"id": 9002}}),
            false,
            None,
            None,
        );

        let (logs, log_guard) = capture_logs();
        let failed = persist(&state, target, patch).await;
        drop(log_guard);
        // Remove the trigger before any assertion so a failure cannot leave it.
        admin.batch_execute(
            "DROP TRIGGER fail_8012_guard_write ON threads;
             DROP FUNCTION fail_8012_guard_write();",
        )
        .await
        .unwrap();
        let logged = logs.text();

        assert_eq!(failed.outcome, Outcome::PersistFailed);
        assert!(!failed.refused, "a database failure must stay retryable");
        let origin = logged
            .lines()
            .find(|line| line.contains("database statement failed"))
            .unwrap_or_else(|| panic!("the database failure must be logged: {logged}"));
        for field in [
            "comicvine_id=2021",
            "sqlstate=\"23514\"",
            "constraint=\"threads_8012_forced_check\"",
        ] {
            assert!(origin.contains(field), "missing {field}: {origin}");
        }
        assert!(
            !logged.contains("forced guard failure"),
            "the server message must not be logged: {logged}"
        );
        let volume: String = conn
            .query_one(
                "SELECT metadata_json #>> '{volume,id}' FROM external_identities WHERE id = 111",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(volume, "9001", "the shared metadata write must roll back");
    }
}
