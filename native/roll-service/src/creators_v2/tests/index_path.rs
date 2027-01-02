//! Index-path guard for the creator summaries reader (#7891): every statement
//! `load_library` runs for `GET /creators/summaries`, with its own binds.

use super::super::{creator_credits::READER_CREDITS, creators_v2_identity, library::*};
use super::super::library_load::{LIBRARY_ISSUES, LIBRARY_RATINGS};
use crate::{
    db,
    test_support::{index_path::assert_index_path, reset_for_test, test_state},
};
use tokio_postgres::types::ToSql;

/// Name, SQL, binds, guarded relations.
type Statement<'a> = (&'a str, &'a str, &'a [&'a (dyn ToSql + Sync)], &'a [&'a str]);

#[tokio::test]
async fn creator_summary_readers_have_index_paths() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let user = 1i32;
    let creators = vec![117106i64, 40985];
    let threads = Some(vec![10i64, 11]);
    let candidate_threads = vec![10i64, 11];
    let manual_creators = vec![117106i64];
    let manual_threads = vec![10i64];
    let manual_names = vec![Some("Writer One".to_string())];
    let manual_roles = vec![Some("writer".to_string())];
    let issues = Some(vec![101i64, 102, 201]);
    let characters = false;
    let coverage = creators_v2_identity::coverage_sql();
    let candidates = candidate_identity_threads_sql();
    let manual_candidates = manual_candidate_threads_sql();
    let summary = super::super::summaries::summary_aggregate_sql();
    let statements: [Statement; 9] = [
        (
            "coverage",
            &coverage,
            &[&user],
            &[
                "issues",
                "threads",
                "events",
                "external_identities",
                "issue_external_identity_mappings",
            ],
        ),
        (
            "candidate identity threads",
            &candidates,
            &[&user, &creators],
            &["issues", "threads", "issue_external_identity_mappings"],
        ),
        (
            "candidate manual threads",
            &manual_candidates,
            &[&user, &creators],
            &["threads", "thread_manual_credits"],
        ),
        (
            "library issues",
            LIBRARY_ISSUES,
            &[&user, &threads],
            &["issues", "threads"],
        ),
        (
            "manual credits",
            MANUAL_CREDIT_ROWS,
            &[&user, &threads],
            &["threads"],
        ),
        (
            "provider credits",
            READER_CREDITS,
            &[&user, &issues, &characters],
            &[
                "issues",
                "threads",
                "external_identities",
                "issue_external_identity_mappings",
            ],
        ),
        (
            "ratings",
            LIBRARY_RATINGS,
            &[&user, &issues],
            &["events", "issues", "threads"],
        ),
        (
            "identity dedupe",
            creators_v2_identity::DEDUPE,
            &[&user, &issues],
            &[
                "issues",
                "threads",
                "external_identities",
                "issue_external_identity_mappings",
            ],
        ),
        (
            "summary aggregate",
            &summary,
            &[
                &user,
                &candidate_threads,
                &creators,
                &manual_creators,
                &manual_threads,
                &manual_names,
                &manual_roles,
            ],
            &[
                "issues",
                "threads",
                "events",
                "external_identities",
                "issue_external_identity_mappings",
                "catalog_issues",
                "comicvine_issue_entities",
                "comicvine_entities",
            ],
        ),
    ];
    for (name, sql, binds, guarded) in statements {
        assert_index_path(&mut client, sql, binds, guarded)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}

/// Index-path guard for the SQL-backed discovery reader (#8381): every
/// statement `load_discoveries` runs, with its own binds. The aggregate is
/// the single set-based read that replaced the full-library transfer, so its
/// guards mirror the summary aggregate's plus the catalog-link evidence
/// table the canonical election joins.
#[tokio::test]
async fn discovery_reader_has_index_paths() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let user = 1i32;
    let threads = vec![10i64, 11];
    let manual_creators = vec![117106i64];
    let manual_threads = vec![10i64];
    let manual_names = vec![Some("Writer One".to_string())];
    let manual_roles = vec![Some("writer".to_string())];
    let discovery = super::super::discovery_loader::discovery_aggregate_sql();
    let statements: [Statement; 3] = [
        (
            "discovery thread ids",
            "SELECT id::bigint FROM threads WHERE user_id = $1",
            &[&user],
            &["threads"],
        ),
        (
            "discovery manual credits",
            &MANUAL_CREDIT_ROWS,
            &[&user, &threads],
            &["threads"],
        ),
        (
            "discovery aggregate",
            &discovery,
            &[
                &user,
                &threads,
                &manual_creators,
                &manual_threads,
                &manual_names,
                &manual_roles,
            ],
            &[
                "issues",
                "threads",
                "events",
                "external_identities",
                "issue_external_identity_mappings",
                "catalog_issues",
                "comicvine_issue_entities",
                "comicvine_entities",
            ],
        ),
    ];
    for (name, sql, binds, guarded) in statements {
        assert_index_path(&mut client, sql, binds, guarded)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
