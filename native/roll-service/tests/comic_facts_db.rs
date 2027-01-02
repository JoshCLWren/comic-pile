#![allow(clippy::unwrap_used, clippy::expect_used)]
//! DB regression for #8269: one shared query returns a catalog comic's visible
//! facts (its own and its series') with roles, every source, and admin
//! correction handling.

use comicpile_roll_service::{comic_facts, db, test_support, AppState};
use std::sync::Arc;
use tokio_postgres::Client;

#[allow(dead_code)]
const _DB_ROUTE_GUARD: &str = "test_support::test_state test_support::reset_for_test";

async fn database() -> (Arc<AppState>, tokio::sync::MutexGuard<'static, ()>) {
    let state = test_support::test_state(2)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let guard = test_support::reset_for_test(&state).await;
    (state, guard)
}

async fn seed_catalog(client: &Client) {
    // Minimal catalog graph: one series, one issue in that series.
    client
        .execute(
            "INSERT INTO external_identities
                (id, provider, entity_type, external_id, external_url, metadata_json,
                 provider_updated_at, created_at, updated_at)
             VALUES
                (9001, 'comicvine', 'series', 'cv-series-1', NULL, '{}'::jsonb, NULL, now(), now()),
                (9002, 'comicvine', 'issue', 'cv-issue-1', NULL, '{}'::jsonb, NULL, now(), now())",
            &[],
        )
        .await
        .expect("seed external identities");
    client
        .execute(
            "INSERT INTO catalog_series
                (id, canonical_external_identity_id, created_at, updated_at)
             VALUES (100, 9001, now(), now())",
            &[],
        )
        .await
        .expect("seed catalog series");
    client
        .execute(
            "INSERT INTO catalog_issues
                (id, canonical_external_identity_id, catalog_series_id, created_at, updated_at)
             VALUES (200, 9002, 100, now(), now())",
            &[],
        )
        .await
        .expect("seed catalog issue");
}

#[tokio::test]
async fn comic_facts_returns_visible_issue_and_series_facts_with_correction_context() {
    let (state, _guard) = database().await;
    let mut client = db::checkout(&state).await.expect("db checkout");
    seed_catalog(&client).await;

    // Entities.
    let alice: i64 = client
        .query_one(
            "INSERT INTO entities (kind, display_name, normalized_name)
             VALUES ('person', 'Alice Writer', 'alice writer') RETURNING id",
            &[],
        )
        .await
        .expect("alice")
        .get(0);
    let bob: i64 = client
        .query_one(
            "INSERT INTO entities (kind, display_name, normalized_name)
             VALUES ('character', 'Bob Hero', 'bob hero') RETURNING id",
            &[],
        )
        .await
        .expect("bob")
        .get(0);
    let hidden_person: i64 = client
        .query_one(
            "INSERT INTO entities (kind, display_name, normalized_name)
             VALUES ('person', 'Hidden Person', 'hidden person') RETURNING id",
            &[],
        )
        .await
        .expect("hidden person")
        .get(0);
    let carol: i64 = client
        .query_one(
            "INSERT INTO entities (kind, display_name, normalized_name)
             VALUES ('person', 'Carol Artist', 'carol artist') RETURNING id",
            &[],
        )
        .await
        .expect("carol")
        .get(0);

    // Fact A: issue fact, two agreeing sources => one fact listing both.
    let fact_a: i64 = client
        .query_one(
            "INSERT INTO facts
                (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
             VALUES (200, NULL, $1, 'writer', 'credit') RETURNING id",
            &[&alice],
        )
        .await
        .expect("fact a")
        .get(0);
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, comicvine_issue_external_identity_id, source_record_ref, last_seen_at)
             VALUES ($1, 'comicvine', 9002, 'cv-rec-1', now())",
            &[&fact_a],
        )
        .await
        .expect("fact a comicvine source");
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, gcd_source_ref, source_record_ref, last_seen_at)
             VALUES ($1, 'gcd', 'gcd-issue-1', 'gcd-rec-1', now())",
            &[&fact_a],
        )
        .await
        .expect("fact a gcd source");

    // Fact B: whole-fact hide => absent.
    let fact_b: i64 = client
        .query_one(
            "INSERT INTO facts
                (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
             VALUES (200, NULL, $1, 'inker', 'credit') RETURNING id",
            &[&hidden_person],
        )
        .await
        .expect("fact b")
        .get(0);
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, gcd_source_ref, source_record_ref, last_seen_at)
             VALUES ($1, 'gcd', 'gcd-issue-hidden', 'gcd-rec-hidden', now())",
            &[&fact_b],
        )
        .await
        .expect("fact b source");
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, is_correction, target_source_kind, target_record_ref, note, last_seen_at)
             VALUES ($1, 'admin', true, NULL, NULL, 'wrong', now())",
            &[&fact_b],
        )
        .await
        .expect("fact b whole-fact hide");

    // Fact C: series fact inherited by the issue.
    let fact_c: i64 = client
        .query_one(
            "INSERT INTO facts
                (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
             VALUES (NULL, 100, $1, NULL, 'character') RETURNING id",
            &[&bob],
        )
        .await
        .expect("fact c")
        .get(0);
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, comicvine_series_external_identity_id, source_record_ref, last_seen_at)
             VALUES ($1, 'comicvine', 9001, 'cv-series-rec-1', now())",
            &[&fact_c],
        )
        .await
        .expect("fact c source");

    // Fact D: two sources, one suppressed by source-targeted correction.
    // Also proves correction survives source deletion/reassertion.
    let fact_d: i64 = client
        .query_one(
            "INSERT INTO facts
                (subject_catalog_issue_id, subject_catalog_series_id, entity_id, role, fact_kind)
             VALUES (200, NULL, $1, 'colorist', 'credit') RETURNING id",
            &[&carol],
        )
        .await
        .expect("fact d")
        .get(0);
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, comicvine_issue_external_identity_id, source_record_ref, last_seen_at)
             VALUES ($1, 'comicvine', 9002, 'cv-rec-wrong', now())",
            &[&fact_d],
        )
        .await
        .expect("fact d wrong comicvine source");
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, gcd_source_ref, source_record_ref, last_seen_at)
             VALUES ($1, 'gcd', 'gcd-issue-2', 'gcd-rec-2', now())",
            &[&fact_d],
        )
        .await
        .expect("fact d gcd source");
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, is_correction, target_source_kind, target_record_ref, note, last_seen_at)
             VALUES ($1, 'admin', true, 'comicvine', 'cv-rec-wrong', 'bad import', now())",
            &[&fact_d],
        )
        .await
        .expect("fact d targeted correction");

    // Reassert the wrong source (delete + insert) - correction must still win.
    client
        .execute(
            "DELETE FROM fact_sources
             WHERE fact_id = $1 AND source_kind = 'comicvine' AND is_correction = false
               AND source_record_ref = 'cv-rec-wrong'",
            &[&fact_d],
        )
        .await
        .expect("delete wrong source for reassertion");
    client
        .execute(
            "INSERT INTO fact_sources
                (fact_id, source_kind, comicvine_issue_external_identity_id, source_record_ref, last_seen_at)
             VALUES ($1, 'comicvine', 9002, 'cv-rec-wrong', now())",
            &[&fact_d],
        )
        .await
        .expect("reassert wrong source");

    let facts = comic_facts::comic_facts_for_issue(&*client, 200)
        .await
        .expect("query comic facts");

    // Fact B (whole-fact hide) is absent.
    assert!(
        facts.iter().all(|f| f.fact_id != fact_b),
        "hidden fact must be absent: {facts:?}"
    );

    // Fact A: one fact listing both agreeing sources.
    let a = facts
        .iter()
        .find(|f| f.fact_id == fact_a)
        .expect("fact A present");
    assert_eq!(a.subject_scope, comic_facts::FactSubjectScope::Issue);
    assert_eq!(a.role.as_deref(), Some("writer"));
    assert_eq!(a.entity_display_name, "Alice Writer");
    let mut a_sources: Vec<String> = a
        .sources
        .iter()
        .filter(|s| !s.is_correction)
        .map(|s| s.source_kind.clone())
        .collect();
    a_sources.sort();
    assert_eq!(a_sources, vec!["comicvine".to_string(), "gcd".to_string()]);

    // Fact C: inherited series fact.
    let c = facts
        .iter()
        .find(|f| f.fact_id == fact_c)
        .expect("series fact inherited");
    assert_eq!(c.subject_scope, comic_facts::FactSubjectScope::Series);
    assert_eq!(c.subject_catalog_series_id, Some(100));
    assert_eq!(c.entity_display_name, "Bob Hero");
    assert_eq!(c.fact_kind, "character");

    // Fact D: suppressed source stays suppressed after reassertion; good source remains.
    let d = facts
        .iter()
        .find(|f| f.fact_id == fact_d)
        .expect("fact D present");
    let d_support: Vec<_> = d.sources.iter().filter(|s| !s.is_correction).collect();
    assert_eq!(d_support.len(), 1, "only unsuppressed source remains: {d:?}");
    assert_eq!(d_support[0].source_kind, "gcd");
    assert_eq!(d_support[0].source_record_ref.as_deref(), Some("gcd-rec-2"));
    // Correction context preserved.
    let corrections: Vec<_> = d.sources.iter().filter(|s| s.is_correction).collect();
    assert_eq!(corrections.len(), 1, "correction context preserved: {d:?}");
    assert_eq!(corrections[0].target_source_kind.as_deref(), Some("comicvine"));
    assert_eq!(corrections[0].target_record_ref.as_deref(), Some("cv-rec-wrong"));

    // Plan has no sequential scan with enable_seqscan = off.
    let tx = client.transaction().await.expect("plan tx");
    tx.execute("SET LOCAL enable_seqscan = off", &[])
        .await
        .expect("disable seqscan");
    let plan_rows = tx
        .query(
            &format!("EXPLAIN (FORMAT TEXT) {}", comic_facts::COMIC_FACTS_SQL),
            &[&200_i64],
        )
        .await
        .expect("explain comic facts query");
    let plan: String = plan_rows
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect::<Vec<_>>()
        .join("\n");
    tx.rollback().await.expect("rollback plan tx");
    assert!(
        !plan.to_lowercase().contains("seq scan"),
        "plan must not use sequential scan:\n{plan}"
    );
}
