//! Index-path guard for both executed offer-input statements (#7888).

use super::super::preauthenticated_statement;
use crate::{
    db,
    reading_graph::diagnostics::{detail_statement, graph_statement},
    test_support::{index_path::assert_index_path, reset_for_test, test_state},
};

#[tokio::test]
async fn offer_input_readers_have_index_paths() {
    let state = test_state(1).await.expect("local test database");
    // Another test truncating mid-EXPLAIN deadlocks, so share the fixture lock.
    let _guard = reset_for_test(&state).await;
    let mut client = db::checkout(&state).await.expect("test connection");
    let user = 1i32;
    for (name, sql) in [
        ("offer snapshot", preauthenticated_statement()),
        ("reading graph", graph_statement()),
    ] {
        assert_index_path(
            &mut client,
            sql,
            &[&user],
            &[
                "issues",
                "threads",
                "custom_cbl_entries",
                "external_identities",
                "issue_external_identity_mappings",
            ],
        )
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"));
    }
    // The graph reads must not grow with other readers' prerequisites.
    assert_index_path(&mut client, graph_statement(), &[&user], &["dependencies"])
        .await
        .unwrap_or_else(|error| panic!("reading graph prerequisites: {error}"));
    let none: Vec<i32> = Vec::new();
    assert_index_path(
        &mut client,
        detail_statement(),
        &[&user, &none, &none, &none, &none, &none, &0_i64],
        &["issues", "threads", "custom_cbl_entries", "dependencies"],
    )
    .await
    .unwrap_or_else(|error| panic!("reading graph names: {error}"));
}
