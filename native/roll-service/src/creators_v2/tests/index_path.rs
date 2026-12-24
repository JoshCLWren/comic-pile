//! Index-path guard for the creator summaries reader (#7891): every statement
//! `load_library` runs for `GET /creators/summaries`, with its own binds.

use super::super::{creator_credits::READER_CREDITS, creators_v2_identity, library::*};
use super::super::library_load::{LIBRARY_ISSUES, LIBRARY_RATINGS};
use crate::{
    db,
    test_support::{index_path::assert_index_path, test_state},
};
use tokio_postgres::types::ToSql;

#[tokio::test]
async fn creator_summary_readers_have_index_paths() {
    let state = test_state(1).await.expect("local test database");
    let mut client = db::checkout(&state).await.expect("test connection");
    let user = 1i32;
    let creators = vec![117106i64, 40985];
    let threads = Some(vec![10i64, 11]);
    let issues = Some(vec![101i64, 102, 201]);
    let characters = false;
    let coverage = creators_v2_identity::coverage_sql();
    let candidates = candidate_identity_threads_sql();
    let statements: [(&str, &str, &[&(dyn ToSql + Sync)], &[&str]); 8] = [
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
            MANUAL_CREDIT_NAMES,
            &[&user],
            &["threads"],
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
    ];
    for (name, sql, binds, guarded) in statements {
        assert_index_path(&mut client, sql, binds, guarded)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
