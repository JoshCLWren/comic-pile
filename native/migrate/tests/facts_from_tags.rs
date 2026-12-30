#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8271: admin-reviewed copy of tag-only character/team/arc facts into shared
//! facts (part of #7575).
//!
//! The migration itself is additive and copies nothing. These tests run the
//! guarded review and copy functions on disposed local Postgres databases and
//! prove: a tag-only character becomes a fact with real GCD provenance; an
//! ambiguous name is reported with candidate entities and never merged; every
//! tag row and assignment stays byte-identical; private tags and unresolved
//! cases stay on the report unchanged; replay is idempotent.

use std::time::{SystemTime, UNIX_EPOCH};

use comicpile_migrate::{connect, run};
use tokio_postgres::Client;

fn admin_url() -> String {
    std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .or_else(|_| std::env::var("MIGRATE_DATABASE_URL"))
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("RUST_ROLL_TEST_DATABASE_URL, MIGRATE_DATABASE_URL, or DATABASE_URL is required")
}

fn db_name(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{prefix}_{}_{}", std::process::id(), nanos)
}

fn with_db(url: &str, db: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (url, None),
    };
    let prefix = base
        .rsplit_once('/')
        .map(|(prefix, _)| prefix)
        .expect("database url has path");
    match query {
        Some(query) => format!("{prefix}/{db}?{query}"),
        None => format!("{prefix}/{db}"),
    }
}

async fn count(
    client: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    client.query_one(sql, params).await.expect("count").get(0)
}

async fn scalar_i64(
    client: &Client,
    sql: &str,
    params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> i64 {
    client.query_one(sql, params).await.expect("scalar").get(0)
}

async fn exec(client: &Client, sql: &str, params: &[&(dyn tokio_postgres::types::ToSql + Sync)]) {
    client.execute(sql, params).await.expect("execute");
}

/// Exact, ordered content of both tag tables (tag rows and assignments).
async fn tag_snapshot(client: &Client) -> (Vec<String>, Vec<String>) {
    let tags = client
        .query("SELECT t::text FROM public.tags t ORDER BY t.id", &[])
        .await
        .expect("tag rows")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    let assignments = client
        .query(
            "SELECT a::text FROM public.tag_assignments_arc a ORDER BY a.id",
            &[],
        )
        .await
        .expect("assignment rows")
        .into_iter()
        .map(|row| row.get::<_, String>(0))
        .collect();
    (tags, assignments)
}

async fn reason_count(client: &Client, reason: &str) -> i64 {
    count(
        client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_reviews WHERE reason = $1",
        &[&reason],
    )
    .await
}

async fn review_id(client: &Client, tag_name: &str) -> i64 {
    scalar_i64(
        client,
        "SELECT r.id FROM public.fact_tag_copy_reviews r
         JOIN public.tags t ON t.id = r.tag_id
         WHERE t.name = $1",
        &[&tag_name],
    )
    .await
}

fn sqlstate_of(error: &tokio_postgres::Error) -> String {
    error
        .as_db_error()
        .map(|err| err.code().code().to_owned())
        .unwrap_or_default()
}

async fn insert_entity(client: &Client, kind: &str, name: &str) -> i64 {
    client
        .query_one(
            "INSERT INTO public.entities (kind, display_name, normalized_name)
             VALUES ($1, $2, $3) RETURNING id",
            &[&kind, &name, &name.to_ascii_lowercase()],
        )
        .await
        .expect("entity")
        .get(0)
}

async fn insert_tag(
    client: &Client,
    name: &str,
    scope: &str,
    owner_user_id: Option<i32>,
) -> i32 {
    client
        .query_one(
            "INSERT INTO public.tags
                (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ($1, lower($1), $2, $3, '#DC2626', now(), now())
             RETURNING id",
            &[&name, &scope, &owner_user_id],
        )
        .await
        .expect("tag")
        .get(0)
}

async fn assign_tag(
    client: &Client,
    tag_id: i32,
    issue_id: Option<i32>,
    thread_id: Option<i32>,
) {
    client
        .execute(
            "INSERT INTO public.tag_assignments_arc
                (tag_id, created_at, issue_id, thread_id)
             VALUES ($1, now(), $2, $3)",
            &[&tag_id, &issue_id, &thread_id],
        )
        .await
        .expect("tag assignment");
}

#[tokio::test]
async fn reviewed_tag_facts_copy_only_unambiguous_matches_and_never_touch_tags() {
    let admin = admin_url();
    let temp_db = db_name("comicpile_facts_from_tags");
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let mut client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client).await.expect("run migrations");

    // Applying the migration must not have populated the review report.
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
            &[]
        )
        .await,
        0,
        "migration applies no automatic data copy"
    );

    let admin_user: i32 = client
        .query_one(
            "INSERT INTO public.users (username, is_admin) VALUES ('facts-admin', true) RETURNING id",
            &[],
        )
        .await
        .expect("admin user")
        .get(0);
    let reader_user: i32 = client
        .query_one(
            "INSERT INTO public.users (username, is_admin) VALUES ('facts-reader', false) RETURNING id",
            &[],
        )
        .await
        .expect("reader user")
        .get(0);

    let series_identity: i32 = client
        .query_one(
            "INSERT INTO public.external_identities
                (provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ('comicvine', 'series', '4050-700', '{}'::json, now(), now())
             RETURNING id",
            &[],
        )
        .await
        .expect("series identity")
        .get(0);
    let series_id: i64 = client
        .query_one(
            "INSERT INTO public.catalog_series
                (canonical_external_identity_id, created_at, updated_at)
             VALUES ($1, now(), now()) RETURNING id",
            &[&series_identity],
        )
        .await
        .expect("catalog series")
        .get(0);

    let mut issue_identities = Vec::new();
    for external in ["4000-701", "4000-702", "4000-703"] {
        let identity: i32 = client
            .query_one(
                "INSERT INTO public.external_identities
                    (provider, entity_type, external_id, metadata_json, created_at, updated_at)
                 VALUES ('comicvine', 'issue', $1, '{}'::json, now(), now())
                 RETURNING id",
                &[&external],
            )
            .await
            .expect("issue identity")
            .get(0);
        issue_identities.push(identity);
    }
    let mut catalog_issues = Vec::new();
    for identity in &issue_identities {
        let id: i64 = client
            .query_one(
                "INSERT INTO public.catalog_issues
                    (canonical_external_identity_id, catalog_series_id, created_at, updated_at)
                 VALUES ($1, $2, now(), now()) RETURNING id",
                &[identity, &series_id],
            )
            .await
            .expect("catalog issue")
            .get(0);
        catalog_issues.push(id);
    }

    let thread_a: i32 = client
        .query_one(
            "INSERT INTO public.threads
                (title, format, issues_remaining, queue_position, status, user_id, catalog_series_id)
             VALUES ('Thread A', 'single', 1, 1, 'active', $1, $2) RETURNING id",
            &[&reader_user, &series_id],
        )
        .await
        .expect("thread A")
        .get(0);
    let thread_b: i32 = client
        .query_one(
            "INSERT INTO public.threads
                (title, format, issues_remaining, queue_position, status, user_id, catalog_series_id)
             VALUES ('Thread B', 'single', 1, 1, 'active', $1, $2) RETURNING id",
            &[&reader_user, &series_id],
        )
        .await
        .expect("thread B")
        .get(0);

    let issue_a: i32 = client
        .query_one(
            "INSERT INTO public.issues
                (thread_id, issue_number, status, created_at, \"position\", catalog_issue_id)
             VALUES ($1, '1', 'unread', now(), 1, $2) RETURNING id",
            &[&thread_a, &catalog_issues[0]],
        )
        .await
        .expect("issue A")
        .get(0);
    let issue_unmapped: i32 = client
        .query_one(
            "INSERT INTO public.issues
                (thread_id, issue_number, status, created_at, \"position\", catalog_issue_id)
             VALUES ($1, '2', 'unread', now(), 2, NULL) RETURNING id",
            &[&thread_a],
        )
        .await
        .expect("unmapped issue")
        .get(0);

    let ben = insert_entity(&client, "character", "Ben Urich").await;
    let defenders = insert_entity(&client, "team", "Defenders").await;
    let big_arc = insert_entity(&client, "story_arc", "Big Arc").await;
    let ace_one = insert_entity(&client, "character", "Ace").await;
    let ace_two = insert_entity(&client, "character", "Ace").await;
    assert_ne!(
        ace_one, ace_two,
        "same-name characters are distinct entities"
    );
    let existing_hero = insert_entity(&client, "character", "Existing Hero").await;
    insert_entity(&client, "character", "Private Hero").await;
    insert_entity(&client, "character", "No Provenance").await;
    insert_entity(&client, "character", "Unmapped Hero").await;
    let entities_before = count(&client, "SELECT COUNT(*) FROM public.entities", &[]).await;

    // A fact that already exists from another source is not tag-only.
    client
        .execute(
            "INSERT INTO public.facts
                (subject_catalog_issue_id, entity_id, fact_kind)
             VALUES ($1, $2, 'character')",
            &[&catalog_issues[0], &existing_hero],
        )
        .await
        .expect("pre-existing fact");

    let tag = |client: &Client, name: &str, scope: &str, owner_user_id: Option<i32>| async move {
        let id: i32 = client
            .query_one(
                "INSERT INTO public.tags
                    (name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
                 VALUES ($1, lower($1), $2, $3, '#DC2626', now(), now())
                 RETURNING id",
                &[&name, &scope, &owner_user_id],
            )
            .await
            .expect("tag")
            .get(0);
        id
    };
    let assign = |client: &Client, tag_id: i32, issue_id: Option<i32>, thread_id: Option<i32>| async move {
        client
            .execute(
                "INSERT INTO public.tag_assignments_arc
                    (tag_id, created_at, issue_id, thread_id)
                 VALUES ($1, now(), $2, $3)",
                &[&tag_id, &issue_id, &thread_id],
            )
            .await
            .expect("tag assignment");
    };

    let t_ben = tag(&client, "character:Ben Urich", "global", None).await;
    assign(&client, t_ben, Some(issue_a), None).await;
    let t_defenders = tag(&client, "team:Defenders", "global", None).await;
    assign(&client, t_defenders, Some(issue_a), None).await;
    let t_arc = tag(&client, "arc:Big Arc", "global", None).await;
    assign(&client, t_arc, None, Some(thread_b)).await;
    let t_ace = tag(&client, "character:Ace", "global", None).await;
    assign(&client, t_ace, Some(issue_a), None).await;
    let t_private = tag(
        &client,
        "character:Private Hero",
        "private",
        Some(admin_user),
    )
    .await;
    assign(&client, t_private, Some(issue_a), None).await;
    let t_unknown = tag(&client, "character:Unknown Person", "global", None).await;
    assign(&client, t_unknown, Some(issue_a), None).await;
    let t_no_provenance = tag(&client, "character:No Provenance", "global", None).await;
    assign(&client, t_no_provenance, Some(issue_a), None).await;
    let t_unmapped = tag(&client, "character:Unmapped Hero", "global", None).await;
    assign(&client, t_unmapped, Some(issue_unmapped), None).await;
    let t_existing = tag(&client, "character:Existing Hero", "global", None).await;
    assign(&client, t_existing, Some(issue_a), None).await;
    let t_empty = tag(&client, "character:", "global", None).await;
    assign(&client, t_empty, Some(issue_a), None).await;
    let t_wrong_kind = tag(&client, "character:Defenders", "global", None).await;
    assign(&client, t_wrong_kind, Some(issue_a), None).await;
    let t_other = tag(&client, "favorite", "global", None).await;
    assign(&client, t_other, Some(issue_a), None).await;

    let tags_before = tag_snapshot(&client).await;
    let facts_before = count(&client, "SELECT COUNT(*) FROM public.facts", &[]).await;
    let sources_before = count(&client, "SELECT COUNT(*) FROM public.fact_sources", &[]).await;

    // Step 1: list the review report; nothing is copied yet.
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review");
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
            &[]
        )
        .await,
        12,
        "one review row per character:/team:/arc: assignment"
    );
    assert_eq!(reason_count(&client, "ambiguous_name").await, 1);
    assert_eq!(reason_count(&client, "private_tag").await, 1);
    assert_eq!(reason_count(&client, "empty_name").await, 1);
    assert_eq!(reason_count(&client, "no_catalog_subject").await, 1);
    assert_eq!(reason_count(&client, "no_entity_match").await, 2);
    assert_eq!(reason_count(&client, "already_in_facts").await, 1);
    assert_eq!(reason_count(&client, "missing_gcd_provenance").await, 4);
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
            &[]
        )
        .await,
        2,
        "both Ace candidates are listed"
    );
    let ace_review = review_id(&client, "character:Ace").await;
    let ace_candidates: Vec<i64> = client
        .query(
            "SELECT entity_id FROM public.fact_tag_copy_review_candidates
             WHERE review_id = $1 ORDER BY entity_id",
            &[&ace_review],
        )
        .await
        .expect("candidates")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(ace_candidates, vec![ace_one, ace_two]);
    assert_eq!(
        count(&client, "SELECT COUNT(*) FROM public.facts", &[]).await,
        facts_before,
        "review alone creates no facts"
    );
    assert_eq!(
        tag_snapshot(&client).await,
        tags_before,
        "review changes no tags"
    );

    // Step 2: admin supplies established GCD provenance for three reviewed
    // unambiguous same-kind matches. Re-running review keeps them ready.
    let ben_review = review_id(&client, "character:Ben Urich").await;
    let defenders_review = review_id(&client, "team:Defenders").await;
    let arc_review = review_id(&client, "arc:Big Arc").await;
    let ben_gcd = "gcd:character:4000-701:ben-urich";
    let defenders_gcd = "gcd:team:4000-701:defenders";
    let arc_gcd = "gcd:story_arc:4050-700:big-arc";
    for (review, gcd) in [
        (ben_review, ben_gcd),
        (defenders_review, defenders_gcd),
        (arc_review, arc_gcd),
    ] {
        exec(
            &client,
            "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = $1 WHERE id = $2",
            &[&gcd, &review],
        )
        .await;
    }
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after provenance");
    assert_eq!(reason_count(&client, "ready").await, 3);
    assert_eq!(reason_count(&client, "missing_gcd_provenance").await, 1);

    // Step 3: guarded copy refuses ambiguous names, blank provenance and
    // non-admin reviewers.
    let ambiguous_copy = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&ace_review, &admin_user, &"gcd:character:4000-701:ace"],
        )
        .await
        .expect_err("ambiguous name cannot be copied");
    assert_eq!(sqlstate_of(&ambiguous_copy), "P0001", "{ambiguous_copy}");
    assert_eq!(reason_count(&client, "ambiguous_name").await, 1);
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
            &[]
        )
        .await,
        2,
        "ambiguous candidates stay listed"
    );

    let blank_ref = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, '   ')",
            &[&ben_review, &admin_user],
        )
        .await
        .expect_err("blank GCD ref cannot be copied");
    assert_eq!(sqlstate_of(&blank_ref), "P0001", "{blank_ref}");

    let non_admin = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&ben_review, &reader_user, &ben_gcd],
        )
        .await
        .expect_err("non-admin cannot copy");
    assert_eq!(sqlstate_of(&non_admin), "P0001", "{non_admin}");
    assert_eq!(
        count(&client, "SELECT COUNT(*) FROM public.facts", &[]).await,
        facts_before,
        "refused copies create no facts"
    );

    // Step 4: copy the three approved matches.
    let ben_fact: i64 = scalar_i64(
        &client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&ben_review, &admin_user, &ben_gcd],
    )
    .await;
    let defenders_fact: i64 = scalar_i64(
        &client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&defenders_review, &admin_user, &defenders_gcd],
    )
    .await;
    let arc_fact: i64 = scalar_i64(
        &client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&arc_review, &admin_user, &arc_gcd],
    )
    .await;

    let row = client
        .query_one(
            "SELECT subject_catalog_issue_id, entity_id, fact_kind::text
             FROM public.facts WHERE id = $1",
            &[&ben_fact],
        )
        .await
        .expect("ben fact");
    let fact_row = (
        row.get::<_, i64>(0),
        row.get::<_, i64>(1),
        row.get::<_, String>(2),
    );
    assert_eq!(fact_row, (catalog_issues[0], ben, "character".to_string()));
    let row = client
        .query_one(
            "SELECT subject_catalog_issue_id, entity_id, fact_kind::text
             FROM public.facts WHERE id = $1",
            &[&defenders_fact],
        )
        .await
        .expect("defenders fact");
    let defenders_row = (
        row.get::<_, i64>(0),
        row.get::<_, i64>(1),
        row.get::<_, String>(2),
    );
    assert_eq!(
        defenders_row,
        (catalog_issues[0], defenders, "team".to_string())
    );
    let row = client
        .query_one(
            "SELECT subject_catalog_series_id, entity_id, fact_kind::text
             FROM public.facts WHERE id = $1",
            &[&arc_fact],
        )
        .await
        .expect("arc fact");
    let arc_row = (
        row.get::<_, Option<i64>>(0),
        row.get::<_, i64>(1),
        row.get::<_, String>(2),
    );
    assert_eq!(arc_row, (Some(series_id), big_arc, "story_arc".to_string()));

    let gcd_sources: Vec<(i64, String, String, String)> = client
        .query(
            "SELECT fact_id, source_kind::text, gcd_source_ref, source_record_ref
             FROM public.fact_sources
             WHERE fact_id IN ($1, $2, $3) ORDER BY fact_id",
            &[&ben_fact, &defenders_fact, &arc_fact],
        )
        .await
        .expect("gcd sources")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
        .collect();
    assert_eq!(
        gcd_sources,
        vec![
            (ben_fact, "gcd".into(), ben_gcd.into(), ben_gcd.into()),
            (
                defenders_fact,
                "gcd".into(),
                defenders_gcd.into(),
                defenders_gcd.into()
            ),
            (arc_fact, "gcd".into(), arc_gcd.into(), arc_gcd.into()),
        ]
    );
    assert_eq!(reason_count(&client, "copied").await, 3);
    assert_eq!(
        count(&client, "SELECT COUNT(*) FROM public.entities", &[]).await,
        entities_before,
        "no entity created or merged from a tag name"
    );
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.entities
             WHERE kind = 'character' AND normalized_name = 'ace'",
            &[]
        )
        .await,
        2,
        "ambiguous Ace entities stay separate"
    );

    // Step 5: re-run review and copy; counts and tag rows are identical.
    let facts_after = count(&client, "SELECT COUNT(*) FROM public.facts", &[]).await;
    let sources_after = count(&client, "SELECT COUNT(*) FROM public.fact_sources", &[]).await;
    let reviews_after = count(
        &client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
        &[],
    )
    .await;
    let candidates_after = count(
        &client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
        &[],
    )
    .await;
    for (review, gcd) in [
        (ben_review, ben_gcd),
        (defenders_review, defenders_gcd),
        (arc_review, arc_gcd),
    ] {
        assert_eq!(
            scalar_i64(
                &client,
                "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
                &[&review, &admin_user, &gcd],
            )
            .await,
            match review {
                r if r == ben_review => ben_fact,
                r if r == defenders_review => defenders_fact,
                _ => arc_fact,
            }
        );
    }
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review replay");
    assert_eq!(
        (facts_after, sources_after, reviews_after, candidates_after),
        (
            count(&client, "SELECT COUNT(*) FROM public.facts", &[]).await,
            count(&client, "SELECT COUNT(*) FROM public.fact_sources", &[]).await,
            count(
                &client,
                "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
                &[],
            )
            .await,
            count(
                &client,
                "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
                &[],
            )
            .await,
        ),
        "replay is idempotent"
    );
    assert_eq!(reason_count(&client, "copied").await, 3);
    assert_eq!(reason_count(&client, "ambiguous_name").await, 1);
    assert_eq!(reason_count(&client, "private_tag").await, 1);

    // Per-kind copied counts and skipped reasons.
    let per_kind: Vec<(String, i64)> = client
        .query(
            "SELECT entity_kind::text, COUNT(*)
             FROM public.fact_tag_copy_reviews
             WHERE reason = 'copied'
             GROUP BY entity_kind ORDER BY entity_kind",
            &[],
        )
        .await
        .expect("per-kind copied counts")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        per_kind,
        vec![
            ("character".into(), 1),
            ("story_arc".into(), 1),
            ("team".into(), 1),
        ]
    );

    // Every tag and assignment row is unchanged, including the private tag.
    assert_eq!(tag_snapshot(&client).await, tags_before);
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.tags WHERE name = 'character:Private Hero'
               AND scope = 'private' AND owner_user_id = $1",
            &[&admin_user],
        )
        .await,
        1,
        "private tag remains private and unchanged"
    );
    assert_eq!(
        count(
            &client,
            "SELECT COUNT(*) FROM public.facts f
             JOIN public.entities e ON e.id = f.entity_id
             WHERE e.normalized_name = 'private hero'",
            &[],
        )
        .await,
        0,
        "private tag never becomes shared catalog metadata"
    );

    // The report listing is index-path under enable_seqscan = off.
    let tx = client.transaction().await.expect("explain tx");
    tx.execute("SET LOCAL enable_seqscan = off", &[])
        .await
        .expect("disable seqscan");
    let plan: String = tx
        .query_one(
            "EXPLAIN (FORMAT TEXT) SELECT id FROM public.fact_tag_copy_reviews
             WHERE reason = 'copied' AND entity_kind = 'character'",
            &[],
        )
        .await
        .expect("explain")
        .get(0);
    assert!(
        !plan.contains("Seq Scan"),
        "review report listing uses an index: {plan}"
    );
    tx.rollback().await.expect("rollback explain tx");

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}
