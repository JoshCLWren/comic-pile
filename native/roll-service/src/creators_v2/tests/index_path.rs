//! Index-path guard for the creator summaries reader (#7891): every statement
//! `load_summaries` runs for `GET /creators/summaries`, with its own binds.

use super::super::{creators_v2_identity, summaries::SUMMARY_SQL};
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
    let coverage = creators_v2_identity::coverage_sql();
    let statements: [Statement; 2] = [
        (
            "bounded summaries aggregation",
            SUMMARY_SQL,
            &[&creators, &user],
            &[
                "issues",
                "threads",
                "external_identities",
                "issue_external_identity_mappings",
                "comicvine_issue_entities",
                "comicvine_entities",
                "events",
                "catalog_issues",
            ],
        ),
        (
            "library-wide coverage",
            &coverage,
            &[&user],
            &[
                "issues",
                "threads",
                "events",
                "external_identities",
                "issue_external_identity_mappings",
                "catalog_issues",
            ],
        ),
    ];
    for (name, sql, binds, guarded) in statements {
        assert_index_path(&mut client, sql, binds, guarded)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
