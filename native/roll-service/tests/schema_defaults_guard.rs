#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Schema defaults guard (#7592, part of #7590).
//!
//! Runs against the canonical disposable PostgreSQL schema built from every
//! migration. The guard fails when a base table gains an unmarked `json`/`jsonb`
//! column, an unconstrained `*_id`/`*_ids` column, or a foreign key without a
//! leading-column index. Exemptions are schema comments only: `external-id` for
//! provider ids, and `legacy: #<open issue>` for debt owned by an open issue.
//! A `legacy:` comment that names a closed issue fails the guard so a fix
//! cannot land while its exemption stays behind.
//!
//! The fixture tests prove each failure mode with a scratch table rolled back
//! inside one transaction. Hard-fails without `RUST_ROLL_TEST_DATABASE_URL`.

#[path = "support/schema_defaults.rs"]
mod schema_defaults;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use schema_defaults::{evaluate, legacy_issues, load_catalog};
use std::collections::BTreeMap;
use tokio_postgres::NoTls;

async fn connect(url: &str) -> tokio_postgres::Client {
    let (client, connection) = tokio_postgres::connect(url, NoTls)
        .await
        .unwrap_or_else(|error| panic!("connect to test database: {error}"));
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
}

/// Read the real GitHub issue state: `true` for open, `false` for closed.
/// Uses `SCHEMA_GUARD_GITHUB_TOKEN`, then `GITHUB_TOKEN`, then `GH_TOKEN`, when
/// set, so CI stays well inside the unauthenticated rate limit.
async fn github_issue_is_open(issue: i64) -> bool {
    const HOST: &str = "api.github.com";
    let tcp = tokio::net::TcpStream::connect((HOST, 443))
        .await
        .unwrap_or_else(|error| panic!("connect to GitHub for issue #{issue}: {error}"));
    let tls = native_tls::TlsConnector::new().expect("TLS connector");
    let tls = tokio_native_tls::TlsConnector::from(tls)
        .connect(HOST, tcp)
        .await
        .unwrap_or_else(|error| panic!("TLS handshake with GitHub for issue #{issue}: {error}"));
    let (mut sender, connection) = http1::handshake(TokioIo::new(tls))
        .await
        .expect("HTTP handshake with GitHub");
    let connection_task = tokio::spawn(async move {
        let _ = connection.await;
    });
    let mut builder = http::Request::builder()
        .method("GET")
        .uri(format!("/repos/JoshCLWren/comic-pile/issues/{issue}"))
        .header("host", HOST)
        .header("user-agent", "comic-pile-schema-guard")
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28");
    let token = std::env::var("SCHEMA_GUARD_GITHUB_TOKEN")
        .ok()
        .or_else(|| std::env::var("GITHUB_TOKEN").ok())
        .or_else(|| std::env::var("GH_TOKEN").ok())
        .filter(|value| !value.trim().is_empty());
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {}", token.trim()));
    }
    let request = builder
        .body(Full::new(Bytes::new()))
        .expect("GitHub issue request");
    let response = sender
        .send_request(request)
        .await
        .unwrap_or_else(|error| panic!("fetch GitHub issue #{issue}: {error}"));
    let status = response.status();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap_or_else(|error| panic!("read GitHub issue #{issue} response: {error}"))
        .to_bytes();
    drop(sender);
    let _ = connection_task.await;
    assert!(
        status.is_success(),
        "GitHub issue #{issue} lookup failed with {status}: {}",
        String::from_utf8_lossy(&body)
    );
    let json: serde_json::Value =
        serde_json::from_slice(&body).expect("GitHub issue response is JSON");
    match json.get("state").and_then(serde_json::Value::as_str) {
        Some("open") => true,
        Some("closed") => false,
        other => panic!("unexpected GitHub state for issue #{issue}: {other:?}"),
    }
}

#[tokio::test]
async fn migrated_schema_passes_the_database_defaults_guard() {
    let url = comicpile_roll_service::test_support::database_url().await;
    let client = connect(&url).await;
    let catalog = load_catalog(&client).await.expect("load catalog");
    let issues = legacy_issues(&catalog);
    let mut states = BTreeMap::new();
    for issue in issues {
        states.insert(issue, github_issue_is_open(issue).await);
    }
    let violations = evaluate(&catalog, &states);
    assert!(
        violations.is_empty(),
        "schema defaults violations:\n{}",
        violations.join("\n")
    );
}

/// Apply `fixture_sql` and evaluate the catalog in a transaction that is always
/// rolled back. Existing legacy markers are treated as open unless listed in
/// `closed_issues`; the live GitHub state is checked by the positive test.
async fn fixture_violations(fixture_sql: &str, closed_issues: &[i64]) -> Vec<String> {
    let admin_url = comicpile_roll_service::test_support::process_admin_url();
    let client = connect(&admin_url).await;
    client.batch_execute("BEGIN").await.unwrap();
    client.batch_execute(fixture_sql).await.unwrap();
    let catalog = load_catalog(&client).await.expect("load catalog");
    let mut states: BTreeMap<i64, bool> = legacy_issues(&catalog)
        .into_iter()
        .map(|issue| (issue, true))
        .collect();
    for issue in closed_issues {
        states.insert(*issue, false);
    }
    let violations = evaluate(&catalog, &states);
    client.batch_execute("ROLLBACK").await.unwrap();
    violations
}

#[tokio::test]
async fn unmarked_jsonb_column_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_json_fixture ( \
             id integer PRIMARY KEY, \
             payload jsonb\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_json_fixture.payload")
            && violations[0].contains("jsonb")
            && violations[0].contains("R1"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn unconstrained_foo_id_column_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_id_fixture ( \
             id integer PRIMARY KEY, \
             foo_id integer\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_id_fixture.foo_id")
            && violations[0].contains("no FK")
            && violations[0].contains("R2"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn unindexed_foreign_key_fails_the_guard() {
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_fk_parent_fixture ( \
             id integer PRIMARY KEY\
         ); \
         CREATE TABLE public.schema_guard_fk_child_fixture ( \
             id integer PRIMARY KEY, \
             parent_id integer REFERENCES public.schema_guard_fk_parent_fixture(id) \
                 ON DELETE CASCADE\
         );",
        &[],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_fk_child_fixture(parent_id)")
            && violations[0].contains("schema_guard_fk_child_fixture_parent_id_fkey")
            && violations[0].contains("R3"),
        "{violations:#?}"
    );
}

#[tokio::test]
async fn legacy_comment_on_closed_issue_fails_the_guard() {
    // #7588 is closed; a marker naming it must fail even though it would
    // otherwise exempt the jsonb column from R1.
    let violations = fixture_violations(
        "CREATE TABLE public.schema_guard_closed_fixture ( \
             id integer PRIMARY KEY, \
             payload jsonb\
         ); \
         COMMENT ON COLUMN public.schema_guard_closed_fixture.payload \
             IS 'legacy: #7588';",
        &[7588],
    )
    .await;
    assert_eq!(violations.len(), 1, "{violations:#?}");
    assert!(
        violations[0].contains("public.schema_guard_closed_fixture.payload")
            && violations[0].contains("closed issue")
            && violations[0].contains("#7588"),
        "{violations:#?}"
    );
}
