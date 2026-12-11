#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Regression test for #6601: V17 personal-state snapshot backfill must re-run
//! under the deploy statement timeout and produce correct snapshots.

use comicpile_migrate::{connect, run};
use std::sync::atomic::{AtomicU32, Ordering};
use tokio_postgres::Client;

static NEXT: AtomicU32 = AtomicU32::new(0);

fn assert_local_server(url: &str) {
    let rest = url
        .strip_prefix("postgresql://")
        .or_else(|| url.strip_prefix("postgres://"))
        .unwrap_or_else(|| panic!("MIGRATE_TEST_DATABASE_URL must be a postgres:// URL"));
    let (main, query) = rest.split_once('?').unwrap_or((rest, ""));
    let authority = main.split('/').next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let mut hosts: Vec<String> = hostport
        .split(',')
        .map(|h| match h.strip_prefix('[') {
            Some(v6) => v6.split(']').next().unwrap_or("").to_string(),
            None => h.rsplit_once(':').map_or(h, |(h, _)| h).to_string(),
        })
        .collect();
    for pair in query.split('&') {
        assert!(
            !pair.split('=').next().unwrap_or("").contains('%'),
            "REFUSING to run destructive migration tests: percent-encoded URL query keys are not allowed"
        );
        if let Some((key, value)) = pair.split_once('=') {
            if key == "host" || key == "hostaddr" {
                hosts = value.split(',').map(str::to_string).collect();
            }
        }
    }
    let local = |h: &String| {
        matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1")
            || h.starts_with('/')
            || h.starts_with("%2F")
    };
    assert!(
        !hosts.is_empty() && hosts.iter().all(local),
        "REFUSING to run destructive migration tests: MIGRATE_TEST_DATABASE_URL must point at a \
         local disposable Postgres (localhost/127.0.0.1/::1/unix socket)"
    );
}

fn admin_url() -> String {
    let url = std::env::var("MIGRATE_TEST_DATABASE_URL")
        .expect("MIGRATE_TEST_DATABASE_URL is required for migration runner tests");
    assert_local_server(&url);
    url
}

fn with_database(url: &str, database: &str) -> String {
    let (head, tail) = url.rsplit_once('/').expect("URL has a database path");
    format!(
        "{head}/{database}{}",
        tail.find('?').map_or("", |index| &tail[index..])
    )
}

struct Scratch {
    name: String,
    url: String,
}

impl Scratch {
    async fn create() -> Scratch {
        let name = format!(
            "migrate_test_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        );
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("CREATE DATABASE {name}"))
            .await
            .unwrap();
        Scratch {
            url: with_database(&admin_url(), &name),
            name,
        }
    }

    async fn client(&self) -> Client {
        connect(&self.url).await.unwrap()
    }

    async fn drop_database(self) {
        let admin = connect(&admin_url()).await.unwrap();
        admin
            .batch_execute(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn v17_backfill_reruns_under_deploy_statement_timeout() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    run(&mut client).await.unwrap();

    // Load fixture data that V12/V13 can turn into global definitions/adoptions.
    client
        .batch_execute(include_str!(
            "../../roll-service/tests/fixtures/global_cbl/equivalent_user2_first.sql"
        ))
        .await
        .unwrap();
    client
        .batch_execute(include_str!(
            "../migrations/V13__global_cbl_backfill_identity_keys.sql"
        ))
        .await
        .unwrap();

    let adoption_count: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_definition_adoptions",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(adoption_count > 0, "fixture should produce adoptions");

    // Simulate the production condition: V17 backfill already ran during run()
    // before adoptions existed, so no snapshots exist yet.
    client
        .batch_execute("DELETE FROM public.global_cbl_personal_state_snapshots")
        .await
        .unwrap();

    // Re-run V17 under the same session-level statement_timeout the deploy
    // migration runner applies (MIGRATE_STATEMENT_TIMEOUT=30s in
    // .github/workflows/deploy-production.yml). Session-level SET (not SET
    // LOCAL) so the bound persists across this batch on the same connection.
    client
        .batch_execute("SET statement_timeout = '30s'")
        .await
        .unwrap();
    let effective_timeout: String = client
        .query_one("SHOW statement_timeout", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        effective_timeout, "30s",
        "statement_timeout must be enforced on this session, not silently discarded"
    );
    client
        .batch_execute(include_str!(
            "../migrations/V17__global_cbl_personal_snapshots.sql"
        ))
        .await
        .unwrap();

    let snapshot_count: i64 = client
        .query_one(
            "SELECT count(*) FROM public.global_cbl_personal_state_snapshots",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(snapshot_count, adoption_count, "one snapshot per adoption");

    // Spot-check snapshot shape: identity keys are present and personal state
    // captures mapped issue/read state for a known adoption (not just a
    // no_issue row that happens to have the effective_eligibility key).
    let row = client
        .query_one(
            "SELECT jsonb_array_length(definition_identity_sequence), \
                    jsonb_array_length(personal_state_json), \
                    (definition_identity_sequence->0 ? 'identity_key'), \
                    EXISTS ( \
                        SELECT 1 \
                        FROM jsonb_array_elements(personal_state_json) elem \
                        WHERE jsonb_typeof(elem->'mapped_issue_id') = 'number' \
                    ), \
                    EXISTS ( \
                        SELECT 1 \
                        FROM public.global_cbl_personal_state_snapshots s, \
                             jsonb_array_elements(s.personal_state_json) elem \
                        JOIN public.issues i \
                          ON i.id = (elem->>'mapped_issue_id')::int \
                        JOIN public.threads t ON t.id = i.thread_id \
                        WHERE jsonb_typeof(elem->'mapped_issue_id') = 'number' \
                          AND t.user_id = s.user_id \
                    ) \
             FROM public.global_cbl_personal_state_snapshots \
             ORDER BY adoption_id LIMIT 1",
            &[],
        )
        .await
        .unwrap();
    let seq_len: i32 = row.get(0);
    let state_len: i32 = row.get(1);
    let has_identity_key: bool = row.get(2);
    let has_mapped_issue: bool = row.get(3);
    let mapped_issue_owned_by_adoption_user: bool = row.get(4);
    assert!(seq_len > 0, "identity sequence should not be empty");
    assert!(
        has_identity_key,
        "identity sequence entries need identity_key"
    );
    assert_eq!(state_len, seq_len, "one personal state row per entry");
    assert!(
        has_mapped_issue,
        "personal state should capture at least one mapped issue, not only no_issue rows"
    );
    assert!(
        mapped_issue_owned_by_adoption_user,
        "mapped issue in snapshot must belong to the adoption's user"
    );

    drop(client);
    db.drop_database().await;
}
