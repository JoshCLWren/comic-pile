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

mod concurrency;
mod deletions;
mod fixture;
mod provenance;

use fixture::*;

#[tokio::test]
async fn reviewed_tag_facts_copy_only_unambiguous_matches_and_never_touch_tags() {
    let mut f = Fixture::new().await;
    let client = &mut f.client;
    let tags_before = tag_snapshot(client).await;
    let facts_before = count(client, "SELECT COUNT(*) FROM public.facts", &[]).await;

    // Step 1: list the review report; nothing is copied yet.
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review");
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
            &[]
        )
        .await,
        11,
        "one review row per character:/team:/arc: assignment"
    );
    assert_eq!(reason_count(client, "ambiguous_name").await, 1);
    assert_eq!(reason_count(client, "private_tag").await, 1);
    assert_eq!(reason_count(client, "empty_name").await, 1);
    assert_eq!(reason_count(client, "no_catalog_subject").await, 1);
    assert_eq!(reason_count(client, "no_entity_match").await, 2);
    assert_eq!(reason_count(client, "already_in_facts").await, 1);
    assert_eq!(reason_count(client, "missing_gcd_provenance").await, 4);
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
            &[]
        )
        .await,
        2,
        "both Ace candidates are listed"
    );
    let ace_review = review_id(client, "character:Ace").await;
    let ace_candidates: Vec<i64> = client
        .query(
            "SELECT entity_id FROM public.fact_tag_copy_review_candidates \
             WHERE review_id = $1 ORDER BY entity_id",
            &[&ace_review],
        )
        .await
        .expect("candidates")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(ace_candidates, vec![f.ace_one, f.ace_two]);
    assert_eq!(
        count(client, "SELECT COUNT(*) FROM public.facts", &[]).await,
        facts_before,
        "review alone creates no facts"
    );
    assert_eq!(
        tag_snapshot(client).await,
        tags_before,
        "review changes no tags"
    );

    // Step 2: admin supplies established GCD provenance for three reviewed
    // unambiguous same-kind matches. Re-running review keeps them ready.
    let ben_review = review_id(client, "character:Ben Urich").await;
    let defenders_review = review_id(client, "team:Defenders").await;
    let arc_review = review_id(client, "arc:Big Arc").await;
    let ben_gcd = "gcd:character:4000-701:ben-urich";
    let defenders_gcd = "gcd:team:4000-701:defenders";
    let arc_gcd = "gcd:story_arc:4050-700:big-arc";
    for (review, gcd) in [
        (ben_review, ben_gcd),
        (defenders_review, defenders_gcd),
        (arc_review, arc_gcd),
    ] {
        exec(
            client,
            "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = $1 WHERE id = $2",
            &[&gcd, &review],
        )
        .await;
    }
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after provenance");
    assert_eq!(reason_count(client, "ready").await, 3);
    assert_eq!(reason_count(client, "missing_gcd_provenance").await, 1);

    // Step 3: guarded copy refuses ambiguous names, blank provenance and
    // non-admin reviewers.
    let ambiguous_copy = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&ace_review, &f.admin_user, &"gcd:character:4000-701:ace"],
        )
        .await
        .expect_err("ambiguous name cannot be copied");
    assert_eq!(sqlstate_of(&ambiguous_copy), "P0001", "{ambiguous_copy}");
    assert_eq!(reason_count(client, "ambiguous_name").await, 1);
    assert_eq!(
        count(
            client,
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
            &[&ben_review, &f.admin_user],
        )
        .await
        .expect_err("blank GCD ref cannot be copied");
    assert_eq!(sqlstate_of(&blank_ref), "P0001", "{blank_ref}");

    let non_admin = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&ben_review, &f.reader_user, &ben_gcd],
        )
        .await
        .expect_err("non-admin cannot copy");
    assert_eq!(sqlstate_of(&non_admin), "P0001", "{non_admin}");
    assert_eq!(
        count(client, "SELECT COUNT(*) FROM public.facts", &[]).await,
        facts_before,
        "refused copies create no facts"
    );

    // Step 4: copy the three approved matches.
    let ben_fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&ben_review, &f.admin_user, &ben_gcd],
    )
    .await;
    let defenders_fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&defenders_review, &f.admin_user, &defenders_gcd],
    )
    .await;
    let arc_fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&arc_review, &f.admin_user, &arc_gcd],
    )
    .await;

    let row = client
        .query_one(
            "SELECT subject_catalog_issue_id, entity_id, fact_kind::text \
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
    assert_eq!(
        fact_row,
        (f.catalog_issue_a, f.ben, "character".to_string())
    );
    let row = client
        .query_one(
            "SELECT subject_catalog_issue_id, entity_id, fact_kind::text \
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
        (f.catalog_issue_a, f.defenders, "team".to_string())
    );
    let row = client
        .query_one(
            "SELECT subject_catalog_series_id, entity_id, fact_kind::text \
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
    assert_eq!(
        arc_row,
        (Some(f.catalog_series), f.big_arc, "story_arc".to_string())
    );

    let gcd_sources: Vec<(i64, String, String, String)> = client
        .query(
            "SELECT fact_id, source_kind::text, gcd_source_ref, source_record_ref \
             FROM public.fact_sources \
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
    assert_eq!(reason_count(client, "copied").await, 3);
    assert_eq!(
        count(client, "SELECT COUNT(*) FROM public.entities", &[]).await,
        f.entities_before,
        "no entity created or merged from a tag name"
    );
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.entities \
             WHERE kind = 'character' AND normalized_name = 'ace'",
            &[],
        )
        .await,
        2,
        "ambiguous Ace entities stay separate"
    );

    // Step 5: re-run review and copy; counts and tag rows are identical.
    let facts_after = count(client, "SELECT COUNT(*) FROM public.facts", &[]).await;
    let sources_after = count(client, "SELECT COUNT(*) FROM public.fact_sources", &[]).await;
    let reviews_after = count(
        client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
        &[],
    )
    .await;
    let candidates_after = count(
        client,
        "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
        &[],
    )
    .await;
    for (review, gcd, expected) in [
        (ben_review, ben_gcd, ben_fact),
        (defenders_review, defenders_gcd, defenders_fact),
        (arc_review, arc_gcd, arc_fact),
    ] {
        assert_eq!(
            scalar_i64(
                client,
                "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
                &[&review, &f.admin_user, &gcd],
            )
            .await,
            expected
        );
    }
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review replay");
    assert_eq!(
        (facts_after, sources_after, reviews_after, candidates_after),
        (
            count(client, "SELECT COUNT(*) FROM public.facts", &[]).await,
            count(client, "SELECT COUNT(*) FROM public.fact_sources", &[]).await,
            count(
                client,
                "SELECT COUNT(*) FROM public.fact_tag_copy_reviews",
                &[],
            )
            .await,
            count(
                client,
                "SELECT COUNT(*) FROM public.fact_tag_copy_review_candidates",
                &[],
            )
            .await,
        ),
        "replay is idempotent"
    );
    assert_eq!(reason_count(client, "copied").await, 3);
    assert_eq!(reason_count(client, "ambiguous_name").await, 1);
    assert_eq!(reason_count(client, "private_tag").await, 1);

    // Per-kind copied counts and skipped reasons.
    let per_kind: Vec<(String, i64)> = client
        .query(
            "SELECT entity_kind::text, COUNT(*) \
             FROM public.fact_tag_copy_reviews \
             WHERE reason = 'copied' \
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
    assert_eq!(tag_snapshot(client).await, tags_before);
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.tags WHERE name = 'character:Private Hero' \
               AND scope = 'private' AND owner_user_id = $1",
            &[&f.admin_user],
        )
        .await,
        1,
        "private tag remains private and unchanged"
    );
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.facts f \
             JOIN public.entities e ON e.id = f.entity_id \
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
    let plan_lines: Vec<String> = tx
        .query(
            "EXPLAIN (FORMAT TEXT) SELECT id FROM public.fact_tag_copy_reviews \
             WHERE reason = 'copied' AND entity_kind = 'character'",
            &[],
        )
        .await
        .expect("explain")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    let plan = plan_lines.join("\n");
    assert!(
        !plan.contains("Seq Scan"),
        "review report listing uses an index: {plan}"
    );
    tx.rollback().await.expect("rollback explain tx");

    f.cleanup().await;
}
