//! Index-path guard for the bounded showcase statements (#8355): every
//! statement the showcase handler runs, with its own binds, must reach the
//! growing reader tables through an index (ADR R4).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::super::bounded::{
    creator_stats_sql, eligible_ids_sql, fallback_sql, scene_sql,
};
use crate::{
    db,
    test_support::{index_path::assert_index_path, reset_for_test, test_state},
};
use tokio_postgres::types::ToSql;

/// Name, SQL, binds, guarded relations.
type Statement<'a> = (&'a str, &'a str, &'a [&'a (dyn ToSql + Sync)], &'a [&'a str]);

#[tokio::test]
async fn showcase_bounded_readers_have_index_paths() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let user = 1i32;
    let batch = vec![100i64, 200];
    let seed = 42i64;
    let eligible = eligible_ids_sql();
    let stats = creator_stats_sql();
    let scene = scene_sql();
    let fallback = fallback_sql();
    let statements: [Statement; 4] = [
        (
            "eligible creator ids",
            &eligible,
            &[&user],
            &[
                "issues",
                "threads",
                "events",
                "issue_external_identity_mappings",
                "external_identities",
                "comicvine_issue_entities",
            ],
        ),
        (
            "creator statistics",
            &stats,
            &[&user, &batch],
            &[
                "issues",
                "threads",
                "events",
                "issue_external_identity_mappings",
                "external_identities",
                "comicvine_issue_entities",
                "comicvine_entities",
            ],
        ),
        (
            "scene candidates",
            &scene,
            &[&user, &batch, &seed],
            &[
                "issues",
                "threads",
                "events",
                "issue_external_identity_mappings",
                "external_identities",
                "comicvine_issue_entities",
                "comicvine_issues",
            ],
        ),
        (
            "fallback candidates",
            &fallback,
            &[&user, &batch],
            &[
                "issues",
                "threads",
                "events",
                "issue_external_identity_mappings",
                "external_identities",
                "comicvine_issue_entities",
                "comicvine_issues",
            ],
        ),
    ];
    for (name, sql, binds, guarded) in statements {
        assert_index_path(&mut client, sql, binds, guarded)
            .await
            .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
}
