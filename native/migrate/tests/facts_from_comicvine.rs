#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8268: ComicVine feed writes keep shared facts current in the same
//! transaction: assertions become facts once a catalog link exists, a
//! successful refresh drops only ComicVine support, other sources and
//! durable admin hides/corrections survive removal and reassertion, a
//! failed or rolled-back refresh deletes nothing, retries are idempotent.

use std::time::{SystemTime, UNIX_EPOCH};

use comicpile_migrate::{connect, run};
use tokio_postgres::Client;

fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required")
}

fn with_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let prefix = base.rsplit_once('/').map(|(p, _)| p).expect("url path");
    match query {
        Some(query) => format!("{prefix}/{db}?{query}"),
        None => format!("{prefix}/{db}"),
    }
}

/// Count rows; `sql` is built only from test-owned integer ids and literals.
async fn n(client: &Client, sql: String) -> i64 {
    client.query_one(&sql, &[]).await.expect("count").get(0)
}

async fn id_of(client: &Client, sql: String) -> i64 {
    client.query_one(&sql, &[]).await.expect("id query").get(0)
}

async fn exec(client: &Client, sql: String) {
    client.execute(&sql, &[]).await.expect("execute");
}
async fn refresh(client: &Client, identity: i32, metadata: &str) {
    exec(
        client,
        format!(
            "UPDATE public.external_identities SET metadata_json = '{metadata}'::json \
             WHERE id = {identity}"
        ),
    )
    .await;
}
async fn identity(client: &Client, entity_type: &str, external_id: &str, metadata: &str) -> i32 {
    id_of(
        client,
        format!(
            "INSERT INTO public.external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', '{entity_type}', '{external_id}', '{metadata}'::json,
                     now(), now())
             RETURNING id::bigint"
        ),
    )
    .await as i32
}
const FULL: &str = r#"{"creator_credits":[{"id":11,"name":"Wanda Writer","role":"writer"},{"id":12,"name":"No Role Person"}],"character_credits":[{"id":21,"name":"Ace"},{"id":22,"name":"Ace"}],"team_credits":[{"id":31,"name":"The Team"}],"story_arc_credits":[{"id":41,"name":"Big Arc"}],"location_credits":[{"id":51,"name":"The City"}]}"#;
const DROPPED: &str = r#"{"creator_credits":[{"id":12,"name":"No Role Person"}],"character_credits":[{"id":21,"name":"Ace Renamed"}],"story_arc_credits":[{"id":41,"name":"Big Arc"}],"location_credits":[{"id":51,"name":"The City"}]}"#;
#[tokio::test]
async fn comicvine_refresh_maintains_shared_facts() {
    let admin = admin_url();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let temp_db = format!("comicpile_facts_cv_{}_{}", std::process::id(), nanos);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let mut client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client).await.expect("run migrations");
    let series_identity = identity(&client, "series", "4050-700", "{}").await;
    let issue_identity = identity(&client, "issue", "4000-701", FULL).await;
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.facts".into()).await,
        0
    );
    // Mapping/link change: creating the catalog rows materializes the
    // facts in the same transaction.
    let series_id = id_of(
        &client,
        format!(
            "INSERT INTO public.catalog_series
                (canonical_external_identity_id, created_at, updated_at)
             VALUES ({series_identity}, now(), now()) RETURNING id::bigint"
        ),
    )
    .await;
    let issue_id = id_of(
        &client,
        format!(
            "INSERT INTO public.catalog_issues
                (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
             VALUES ({issue_identity}, {series_id}, now(), now()) RETURNING id::bigint"
        ),
    )
    .await;
    // Credit + 2 same-name characters + team + arc + location; the
    // role-less person is skipped (credits require a role).
    let facts_for = |kind: &str| {
        format!(
            "SELECT COUNT(*) FROM public.facts
             WHERE subject_catalog_issue_id = {issue_id} AND fact_kind = '{kind}'"
        )
    };
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.facts WHERE subject_catalog_issue_id = {issue_id}"
            )
        )
        .await,
        6
    );
    for kind in ["credit", "team", "story_arc", "location"] {
        assert_eq!(n(&client, facts_for(kind)).await, 1, "one {kind} fact");
    }
    assert_eq!(n(&client, facts_for("character")).await, 2);
    // Same display name, different provider ids: two entities, never merged.
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.entities
             WHERE kind = 'character' AND normalized_name = 'ace'"
                .into()
        )
        .await,
        2
    );
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.fact_sources
                 WHERE source_kind = 'comicvine'
                   AND comicvine_issue_external_identity_id = {issue_identity}
                   AND source_record_ref = 'comicvine:issue:701'"
            )
        )
        .await,
        6
    );
    // Another source supports the writer; an admin hides the arc outright
    // and targets the ComicVine assertion of Ace (21).
    let writer_fact = id_of(
        &client,
        format!(
            "SELECT id FROM public.facts
             WHERE subject_catalog_issue_id = {issue_id} AND fact_kind = 'credit'"
        ),
    )
    .await;
    exec(
        &client,
        format!(
            "INSERT INTO public.fact_sources
                (fact_id, source_kind, gcd_source_ref, source_record_ref)
             VALUES ({writer_fact}, 'gcd', 'gcd-issue-701', 'gcd:issue:701')"
        ),
    )
    .await;
    let arc_fact = id_of(
        &client,
        format!(
            "SELECT id FROM public.facts
             WHERE subject_catalog_issue_id = {issue_id} AND fact_kind = 'story_arc'"
        ),
    )
    .await;
    exec(
        &client,
        format!(
            "INSERT INTO public.fact_sources (fact_id, source_kind, is_correction, note)
             VALUES ({arc_fact}, 'admin', true, 'wrong arc')"
        ),
    )
    .await;
    let ace_fact = id_of(
        &client,
        format!(
            "SELECT f.id FROM public.facts f
             JOIN public.entity_source_ids esi ON esi.entity_id = f.entity_id
             WHERE f.subject_catalog_issue_id = {issue_id}
               AND esi.comicvine_entity_kind = 'character'
               AND esi.comicvine_entity_id = 21"
        ),
    )
    .await;
    exec(
        &client,
        format!(
            "INSERT INTO public.fact_sources
                (fact_id, source_kind, is_correction, target_source_kind, target_record_ref)
             VALUES ({ace_fact}, 'admin', true, 'comicvine', 'comicvine:issue:701')"
        ),
    )
    .await;
    // Successful refresh drops writer/team/one Ace and renames Ace 21.
    refresh(&client, issue_identity, DROPPED).await;
    assert_eq!(n(&client, facts_for("team")).await, 0);
    // Writer still has GCD support: fact stays, ComicVine row removed.
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.fact_sources
                 WHERE fact_id = {writer_fact} AND source_kind = 'gcd'"
            )
        )
        .await,
        1
    );
    assert_eq!(
        n(
            &client,
            format!("SELECT COUNT(*) FROM public.fact_sources WHERE fact_id = {writer_fact}")
        )
        .await,
        1
    );
    assert_eq!(n(&client, facts_for("character")).await, 1);
    let ace_name: String = client
        .query_one(
            "SELECT e.display_name FROM public.entities e
             JOIN public.entity_source_ids esi ON esi.entity_id = e.id
             WHERE esi.comicvine_entity_kind = 'character'
               AND esi.comicvine_entity_id = 21",
            &[],
        )
        .await
        .expect("ace name")
        .get(0);
    assert_eq!(ace_name, "Ace Renamed");
    let before = (
        n(&client, "SELECT COUNT(*) FROM public.facts".into()).await,
        n(&client, "SELECT COUNT(*) FROM public.fact_sources".into()).await,
    );
    refresh(&client, issue_identity, DROPPED).await;
    assert_eq!(
        before,
        (
            n(&client, "SELECT COUNT(*) FROM public.facts".into()).await,
            n(&client, "SELECT COUNT(*) FROM public.fact_sources".into()).await,
        )
    );
    // Refresh dropping the hidden arc and corrected Ace: facts and admin
    // rows survive with no ComicVine support.
    refresh(&client, issue_identity, "{}").await;
    for fact in [arc_fact, ace_fact] {
        assert_eq!(
            n(
                &client,
                format!("SELECT COUNT(*) FROM public.facts WHERE id = {fact}")
            )
            .await,
            1,
            "admin row keeps fact {fact}"
        );
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.fact_sources
                     WHERE fact_id = {fact} AND is_correction"
                )
            )
            .await,
            1
        );
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.fact_sources
                     WHERE fact_id = {fact} AND source_kind = 'comicvine'"
                )
            )
            .await,
            0
        );
    }
    assert_eq!(n(&client, facts_for("location")).await, 0);
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.fact_sources WHERE source_kind = 'gcd'".into()
        )
        .await,
        1
    );
    // Reassertion: support returns under the same record ref, so the
    // durable hide/correction still suppresses it (reader rules, #8269).
    refresh(&client, issue_identity, FULL).await;
    for fact in [arc_fact, ace_fact] {
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.fact_sources
                     WHERE fact_id = {fact} AND source_kind = 'comicvine'
                       AND source_record_ref = 'comicvine:issue:701'"
                )
            )
            .await,
            1
        );
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.fact_sources
                     WHERE fact_id = {fact} AND is_correction"
                )
            )
            .await,
            1
        );
    }
    // Failed refresh (unusable external id): normalize clears typed rows,
    // but that is not evidence an assertion disappeared.
    let cv_support = format!(
        "SELECT COUNT(*) FROM public.fact_sources
         WHERE comicvine_issue_external_identity_id = {issue_identity}"
    );
    let support_before = n(&client, cv_support.clone()).await;
    exec(
        &client,
        format!(
            "UPDATE public.external_identities SET external_id = 'not-an-id'
             WHERE id = {issue_identity}"
        ),
    )
    .await;
    assert_eq!(
        n(&client, cv_support.clone()).await,
        support_before,
        "failed refresh deletes no support"
    );
    // Retry with the id restored resyncs to the feed.
    exec(
        &client,
        format!(
            "UPDATE public.external_identities
             SET external_id = '4000-701', metadata_json = '{DROPPED}'::json
             WHERE id = {issue_identity}"
        ),
    )
    .await;
    assert_eq!(n(&client, facts_for("team")).await, 0, "retry applies drop");
    let tx = client.transaction().await.expect("tx");
    tx.execute(
        &format!(
            "UPDATE public.external_identities SET metadata_json = '{{}}'::json
             WHERE id = {issue_identity}"
        ),
        &[],
    )
    .await
    .expect("tx refresh");
    tx.rollback().await.expect("rollback");
    assert_eq!(
        n(&client, cv_support).await,
        3,
        "ace + arc + location support survives rollback"
    );
    // Relink the catalog subject to another ComicVine issue: old support
    // is removed (GCD and admin-kept facts remain), new assertions attach.
    let other_identity = identity(
        &client,
        "issue",
        "4000-702",
        r#"{"team_credits":[{"id":31,"name":"The Team"}]}"#,
    )
    .await;
    exec(
        &client,
        format!(
            "UPDATE public.catalog_issues
             SET canonical_external_identity_id = {other_identity} WHERE id = {issue_id}"
        ),
    )
    .await;
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.fact_sources
                 WHERE comicvine_issue_external_identity_id = {issue_identity}"
            )
        )
        .await,
        0
    );
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.fact_sources
                 WHERE comicvine_issue_external_identity_id = {other_identity}"
            )
        )
        .await,
        1
    );
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.fact_sources WHERE source_kind = 'gcd'".into()
        )
        .await,
        1,
        "unrelated source preserved through relink"
    );
    assert_eq!(
        n(
            &client,
            format!("SELECT COUNT(*) FROM public.facts WHERE id IN ({arc_fact}, {ace_fact})")
        )
        .await,
        2
    );
    // Concurrent refreshes of two identities asserting the same new
    // character create one entity.
    let mut ids = Vec::new();
    for suffix in 0..2 {
        let concurrent = identity(&client, "issue", &format!("4000-71{suffix}"), "{}").await;
        exec(
            &client,
            format!(
                "INSERT INTO public.catalog_issues
                    (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
                 VALUES ({concurrent}, {series_id}, now(), now())"
            ),
        )
        .await;
        ids.push(concurrent);
    }
    let mut handles = Vec::new();
    for concurrent in ids {
        let url = temp_url.clone();
        handles.push(tokio::spawn(async move {
            let conn = connect(&url).await.expect("concurrent connect");
            conn.execute(
                &format!(
                    "UPDATE public.external_identities
                     SET metadata_json =
                         '{{\"character_credits\":[{{\"id\":99,\"name\":\"Shared Hero\"}}]}}'::json
                     WHERE id = {concurrent}"
                ),
                &[],
            )
            .await
            .expect("concurrent refresh");
        }));
    }
    for handle in handles {
        handle.await.expect("concurrent task");
    }
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.entities
             WHERE kind = 'character' AND normalized_name = 'shared hero'"
                .into()
        )
        .await,
        1
    );
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.entity_source_ids
             WHERE comicvine_entity_kind = 'character' AND comicvine_entity_id = 99"
                .into()
        )
        .await,
        1
    );
    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
