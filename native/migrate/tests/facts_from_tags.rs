#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8271: a tag-only character/team/story-arc fact becomes a shared fact
//! only through the admin-reviewed copy path: the review report lists every
//! namespaced tag assignment with its skip reason, an ambiguous name is
//! reported with its candidate entities and never merged, a copy needs an
//! admin reviewer and an established GCD record key, replay is idempotent,
//! and every tag row and tag assignment stays byte-identical throughout.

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

async fn review(client: &Client) {
    exec(client, "SELECT public.facts_from_tags_review()".into()).await;
}

/// The full report as one deterministic (COLLATE "C") string.
async fn report(client: &Client) -> String {
    client
        .query_one(
            "SELECT string_agg(tag_name || '=' || reason, '|' \
             ORDER BY tag_name COLLATE \"C\", reason COLLATE \"C\") \
             FROM public.fact_tag_copy_reviews",
            &[],
        )
        .await
        .expect("report")
        .get(0)
}

async fn rid(client: &Client, cond: String) -> i64 {
    id_of(
        client,
        format!(
            "SELECT id FROM public.fact_tag_copy_reviews WHERE {cond}"
        ),
    )
    .await
}

async fn copy(
    client: &Client,
    review_id: i64,
    admin_user: i32,
    reference: &str,
) -> Result<i64, tokio_postgres::Error> {
    client
        .query_one(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&review_id, &admin_user, &reference],
        )
        .await
        .map(|row| row.get(0))
}

/// Byte-level snapshot of every tag row and every tag assignment.
async fn tag_state(client: &Client) -> String {
    let tags: String = client
        .query_one(
            "SELECT count(*) || ':' || coalesce(md5(string_agg(row_to_json(t)::text, \
             ',' ORDER BY t.id)), '') FROM public.tags t",
            &[],
        )
        .await
        .expect("tags state")
        .get(0);
    let assignments: String = client
        .query_one(
            "SELECT count(*) || ':' || coalesce(md5(string_agg(row_to_json(a)::text, \
             ',' ORDER BY a.id)), '') FROM public.tag_assignments_arc a",
            &[],
        )
        .await
        .expect("assignments state")
        .get(0);
    format!("{tags} {assignments}")
}

async fn tag(client: &Client, name: &str, scope: &str, owner: Option<i32>) -> i32 {
    let owner_sql = match owner {
        Some(id) => id.to_string(),
        None => "NULL".into(),
    };
    id_of(
        client,
        format!(
            "INSERT INTO public.tags (name, normalized_name, scope, owner_user_id, color, \
             created_at, updated_at) \
             VALUES ('{name}', '{normalized}', '{scope}', {owner_sql}, '#0000ff', now(), now()) \
             RETURNING id",
            normalized = name.to_lowercase()
        ),
    )
    .await as i32
}

async fn assign(client: &Client, tag_id: i32, issue: Option<i32>, thread: Option<i32>) {
    exec(
        client,
        format!(
            "INSERT INTO public.tag_assignments_arc (tag_id, created_at, issue_id, thread_id) \
             VALUES ({tag_id}, now(), {issue}, {thread})",
            issue = match issue {
                Some(id) => id.to_string(),
                None => "NULL".into(),
            },
            thread = match thread {
                Some(id) => id.to_string(),
                None => "NULL".into(),
            },
        ),
    )
    .await;
}

#[tokio::test]
async fn facts_from_tags_copy_is_reviewed_gated_and_tag_preserving() {
    let admin = admin_url();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let temp_db = format!("comicpile_facts_tags_{}_{}", std::process::id(), nanos);
    let admin_client = connect(&admin).await.expect("connect admin db");
    admin_client
        .batch_execute(&format!("CREATE DATABASE \"{temp_db}\""))
        .await
        .expect("create temp db");
    let temp_url = with_db(&admin, &temp_db);
    let client = connect(&temp_url).await.expect("connect temp db");
    run(&mut client.clone()).await.expect("run migrations");

    // Applying the migration copies nothing: the report and its candidates
    // start empty and no GCD fact source exists.
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.fact_tag_copy_reviews".into()).await,
        0
    );
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates".into())
            .await,
        0
    );
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.fact_sources WHERE source_kind = 'gcd'".into())
            .await,
        0
    );

    let admin_user: i32 = id_of(
        &client,
        "INSERT INTO public.users (username, is_admin) VALUES ('facts_admin', true) \
         RETURNING id"
            .into(),
    )
    .await as i32;
    let reader_user: i32 = id_of(
        &client,
        "INSERT INTO public.users (username, is_admin) VALUES ('facts_reader', false) \
         RETURNING id"
            .into(),
    )
    .await as i32;

    let series_identity: i32 = id_of(
        &client,
        "INSERT INTO public.external_identities \
         (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
         VALUES ('comicvine', 'series', '4050-800', '{}'::json, now(), now()) \
         RETURNING id"
            .into(),
    )
    .await as i32;
    let series_id = id_of(
        &client,
        format!(
            "INSERT INTO public.catalog_series \
             (canonical_external_identity_id, created_at, updated_at) \
             VALUES ({series_identity}, now(), now()) RETURNING id"
        ),
    )
    .await;
    let mut catalog_issue_ids = Vec::new();
    for external in ["4000-801", "4000-802"] {
        let identity: i32 = id_of(
            &client,
            format!(
                "INSERT INTO public.external_identities \
                 (provider, entity_type, external_id, metadata_json, created_at, updated_at) \
                 VALUES ('comicvine', 'issue', '{external}', '{{}}'::json, now(), now()) \
                 RETURNING id"
            ),
        )
        .await as i32;
        catalog_issue_ids.push(id_of(
            &client,
            format!(
                "INSERT INTO public.catalog_issues \
                 (canonical_external_identity_id, catalog_series_id, created_at, updated_at) \
                 VALUES ({identity}, {series_id}, now(), now()) RETURNING id"
            ),
        )
        .await);
    }
    let (catalog_a, catalog_b) = (catalog_issue_ids[0], catalog_issue_ids[1]);

    // Entities: one unique match per copyable tag, two same-name characters
    // for the ambiguous case, and a character sharing the team's name to
    // prove matching is kind-scoped.
    let mut entity = |kind: &str, name: &str| {
        let client = &client;
        async move {
            id_of(
                client,
                format!(
                    "INSERT INTO public.entities (kind, display_name, normalized_name) \
                     VALUES ('{kind}', '{name}', '{normalized}') RETURNING id",
                    normalized = name.to_lowercase()
                ),
            )
            .await
        }
    };
    let unique_hero = entity("character", "Unique Hero").await;
    let defenders_team = entity("team", "Defenders").await;
    let _defenders_char = entity("character", "Defenders").await;
    let big_arc = entity("story_arc", "Big Arc").await;
    let _ = entity("story_arc", "Series Arc").await;
    let veteran = entity("character", "Veteran").await;
    let _ace_one = entity("character", "Ace").await;
    let _ace_two = entity("character", "Ace").await;

    // A fact that already exists: its tag must stay 'already_in_facts'.
    exec(
        &client,
        format!(
            "INSERT INTO public.facts (subject_catalog_issue_id, entity_id, fact_kind) \
             VALUES ({catalog_b}, {veteran}, 'character')"
        ),
    )
    .await;

    let thread_id: i32 = id_of(
        &client,
        format!(
            "INSERT INTO public.threads \
             (title, format, issues_remaining, queue_position, status, user_id, \
              catalog_series_id, created_at) \
             VALUES ('Facts Thread', 'ongoing', 0, 0, 'reading', {reader_user}, \
                     {series_id}, now()) RETURNING id"
        ),
    )
    .await as i32;
    let mut issue_ids = Vec::new();
    for (number, position, catalog) in [
        ("1", 0, Some(catalog_a)),
        ("2", 1, Some(catalog_b)),
        ("3", 2, None),
    ] {
        issue_ids.push(id_of(
            &client,
            format!(
                "INSERT INTO public.issues \
                 (thread_id, issue_number, status, position, catalog_issue_id, created_at) \
                 VALUES ({thread_id}, '{number}', 'unread', {position}, {catalog}, now()) \
                 RETURNING id",
                catalog = match catalog {
                    Some(id) => id.to_string(),
                    None => "NULL".into(),
                },
            ),
        )
        .await);
    }
    let (issue_a, issue_b, issue_unmapped) =
        (issue_ids[0] as i32, issue_ids[1] as i32, issue_ids[2] as i32);

    // Global tags on issue A: three copyable kinds, one ambiguous name.
    let hero_tag = tag(&client, "character:Unique Hero", "global", None).await;
    let team_tag = tag(&client, "team:Defenders", "global", None).await;
    let arc_tag = tag(&client, "arc:Big Arc", "global", None).await;
    let ace_tag = tag(&client, "character:Ace", "global", None).await;
    let series_arc_tag = tag(&client, "character:Series Arc", "global", None).await;
    let veteran_tag = tag(&client, "character:Veteran", "global", None).await;
    let nobody_tag = tag(&client, "character:Nobody", "global", None).await;
    let empty_tag = tag(&client, "character:", "global", None).await;
    // A private tag is reader organization, never catalog metadata.
    let private_tag = tag(&client, "character:Private Sidekick", "private", Some(reader_user))
        .await;

    assign(&client, hero_tag, Some(issue_a), None).await;
    assign(&client, team_tag, Some(issue_a), None).await;
    assign(&client, arc_tag, Some(issue_a), None).await;
    assign(&client, ace_tag, Some(issue_a), None).await;
    assign(&client, private_tag, Some(issue_a), None).await;
    assign(&client, series_arc_tag, None, Some(thread_id)).await;
    assign(&client, veteran_tag, Some(issue_b), None).await;
    assign(&client, nobody_tag, Some(issue_b), None).await;
    assign(&client, nobody_tag, Some(issue_unmapped), None).await;
    assign(&client, empty_tag, Some(issue_b), None).await;

    let tags_before = tag_state(&client).await;
    let entities_before =
        n(&client, "SELECT COUNT(*) FROM public.entities".into()).await;

    // First review: every namespaced assignment is listed with its reason.
    review(&client).await;
    assert_eq!(
        report(&client).await,
        "arc:Big Arc=missing_gcd_provenance|character:=empty_name|\
         character:Ace=ambiguous_name|character:Nobody=no_catalog_subject|\
         character:Nobody=no_entity_match|character:Private Sidekick=private_tag|\
         character:Series Arc=missing_gcd_provenance|\
         character:Unique Hero=missing_gcd_provenance|\
         character:Veteran=already_in_facts|team:Defenders=missing_gcd_provenance",
        "every namespaced tag assignment is reported with its skip reason"
    );

    // The ambiguous name lists both candidate entities and merges nothing.
    let ace_review = rid(&client, "tag_name = 'character:Ace'".into()).await;
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates \
                 WHERE review_id = {ace_review}"
            )
        )
        .await,
        2,
        "both same-name entities are reported as candidates"
    );
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.entities WHERE kind = 'character' \
             AND normalized_name = 'ace'"
                .into()
        )
        .await,
        2,
        "an ambiguous name never merges two entities"
    );

    // Refusals before a valid review: no provenance, no admin, not ready.
    let hero_review = rid(
        &client,
        format!(
            "tag_name = 'character:Unique Hero' \
             AND subject_catalog_issue_id = {catalog_a}"
        ),
    )
    .await;
    let team_review = rid(
        &client,
        format!(
            "tag_name = 'team:Defenders' AND subject_catalog_issue_id = {catalog_a}"
        ),
    )
    .await;
    let arc_review = rid(
        &client,
        format!(
            "tag_name = 'arc:Big Arc' AND subject_catalog_issue_id = {catalog_a}"
        ),
    )
    .await;
    let series_arc_review = rid(
        &client,
        format!(
            "tag_name = 'character:Series Arc' \
             AND subject_catalog_series_id = {series_id}"
        ),
    )
    .await;
    let private_review = rid(&client, "tag_name = 'character:Private Sidekick'".into()).await;

    copy(&client, hero_review, admin_user, "  ").await.expect_err("blank ref");
    copy(&client, hero_review, reader_user, "gcd:character:1").await
        .expect_err("non-admin reviewer");
    copy(&client, ace_review, admin_user, "gcd:character:2").await
        .expect_err("ambiguous name");
    copy(&client, private_review, admin_user, "gcd:character:3").await
        .expect_err("private tag");

    // The admin records established GCD keys, including on rows that must
    // stay uncopyable: an annotation never forces readiness.
    let refs = [
        (hero_review, "gcd:character:unique-hero"),
        (team_review, "gcd:team:defenders"),
        (arc_review, "gcd:story-arc:big-arc"),
        (series_arc_review, "gcd:character:series-arc"),
    ];
    for (review_id, reference) in refs {
        exec(
            &client,
            format!(
                "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = '{reference}' \
                 WHERE id = {review_id}"
            ),
        )
        .await;
    }
    for name in ["character:Veteran", "character:Nobody", "character:"] {
        let review_id = rid(&client, format!("tag_name = '{name}'")).await;
        exec(
            &client,
            format!(
                "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = 'gcd:unused' \
                 WHERE id = {review_id}"
            ),
        )
        .await;
    }
    review(&client).await;
    assert_eq!(
        report(&client).await,
        "arc:Big Arc=ready|character:=empty_name|character:Ace=ambiguous_name|\
         character:Nobody=no_catalog_subject|character:Nobody=no_entity_match|\
         character:Private Sidekick=private_tag|character:Series Arc=ready|\
         character:Unique Hero=ready|character:Veteran=already_in_facts|\
         team:Defenders=ready",
        "only annotated, unambiguous, same-kind, global, subject-mapped rows are ready"
    );
    assert_eq!(
        copy(&client, ace_review, admin_user, "gcd:character:2")
            .await
            .expect_err("ambiguous name stays uncopyable")
            .to_string()
            .contains("ambiguous_name"),
        true
    );

    // The reviewed copy: each ready row becomes one fact with one GCD source.
    let mut copied_facts = Vec::new();
    for ((review_id, reference), (kind, subject)) in refs.iter().zip([
        ("character", catalog_a),
        ("team", catalog_a),
        ("story_arc", catalog_a),
        ("story_arc", series_id),
    ]) {
        let fact_id = copy(&client, *review_id, admin_user, reference)
            .await
            .unwrap_or_else(|e| panic!("copy {reference}: {e}"));
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.facts WHERE id = {fact_id} \
                     AND fact_kind = '{kind}' AND role IS NULL"
                )
            )
            .await,
            1,
            "fact {fact_id} is a role-less {kind} fact"
        );
        let subject_cond = if subject == series_id {
            format!("subject_catalog_series_id = {series_id}")
        } else {
            format!("subject_catalog_issue_id = {subject}")
        };
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.facts WHERE id = {fact_id} \
                     AND {subject_cond}"
                )
            )
            .await,
            1,
            "fact {fact_id} carries its catalog subject"
        );
        assert_eq!(
            n(
                &client,
                format!(
                    "SELECT COUNT(*) FROM public.fact_sources WHERE fact_id = {fact_id} \
                     AND source_kind = 'gcd' AND gcd_source_ref = '{reference}' \
                     AND source_record_ref = '{reference}'"
                )
            )
            .await,
            1,
            "fact {fact_id} keeps the established GCD provenance"
        );
        copied_facts.push(fact_id);
    }
    assert_eq!(
        n(
            &client,
            format!(
                "SELECT COUNT(*) FROM public.facts WHERE subject_catalog_issue_id = \
                 {catalog_a}"
            )
        )
        .await,
        3,
        "per-kind counts on issue A: one character, one team, one story arc"
    );

    // Acceptance: every tag row and every tag assignment is unchanged,
    // including the private tag.
    assert_eq!(
        tag_state(&client).await,
        tags_before,
        "no tag row or tag assignment was written, deleted or altered"
    );

    // Re-run idempotence: the review stays stable and a replayed copy adds
    // nothing and returns the same fact.
    review(&client).await;
    assert_eq!(
        report(&client).await,
        "arc:Big Arc=copied|character:=empty_name|character:Ace=ambiguous_name|\
         character:Nobody=no_catalog_subject|character:Nobody=no_entity_match|\
         character:Private Sidekick=private_tag|character:Series Arc=copied|\
         character:Unique Hero=copied|character:Veteran=already_in_facts|\
         team:Defenders=copied"
    );
    review(&client).await;
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.facts".into()).await,
        5,
        "re-run creates no duplicate facts"
    );
    assert_eq!(
        copy(&client, hero_review, admin_user, "gcd:character:unique-hero")
            .await
            .expect("replayed copy"),
        copied_facts[0],
        "replay returns the same fact"
    );
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.fact_sources".into()).await,
        4,
        "replay creates no duplicate source rows"
    );
    copy(&client, hero_review, admin_user, "gcd:character:other")
        .await
        .expect_err("recorded provenance is never overwritten");
    assert_eq!(
        tag_state(&client).await,
        tags_before,
        "tags are still unchanged after replay"
    );

    // Nothing was ever created from a tag name: entity count unchanged, no
    // entity for the unmatchable or private names.
    assert_eq!(
        n(&client, "SELECT COUNT(*) FROM public.entities".into()).await,
        entities_before
    );
    assert_eq!(
        n(
            &client,
            "SELECT COUNT(*) FROM public.entities WHERE normalized_name IN \
             ('nobody', 'private sidekick')"
                .into()
        )
        .await,
        0
    );

    drop(client);
    admin_client
        .batch_execute(&format!("DROP DATABASE \"{temp_db}\" WITH (FORCE)"))
        .await
        .expect("drop temp db");
}