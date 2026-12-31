#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8325 review F2 regression: sibling writers calling
//! `facts_from_tags_review()` and `facts_from_tags_copy_reviewed()` at the same
//! time (including two review rows mapping to the same fact) must serialize
//! without deadlock or constraint failure, produce one shared fact, and leave
//! every tag row and tag assignment unchanged.

use std::sync::Arc;

use crate::fixture::*;
use tokio::sync::Barrier;

#[tokio::test]
async fn concurrent_reviews_and_copies_of_the_same_fact_serialize_without_deadlock() {
    let f = Fixture::new().await;
    let client = &f.client;

    // A second issue in the same catalog issue, assigned the same global
    // character: tag, creates a second distinct review row that resolves to
    // the very same shared fact as the fixture's first Ben Urich assignment.
    let issue_b: i32 = client
        .query_one(
            "INSERT INTO public.issues \
                (thread_id, issue_number, status, created_at, \"position\", catalog_issue_id) \
             SELECT id, '3', 'unread', now(), 3, $1 FROM public.threads \
              WHERE title = 'Thread A' RETURNING id",
            &[&f.catalog_issue_a],
        )
        .await
        .expect("second issue with the same catalog subject")
        .get(0);
    let ben_tag: i32 = client
        .query_one(
            "SELECT t.id FROM public.tags t WHERE t.name = 'character:Ben Urich'",
            &[],
        )
        .await
        .expect("Ben Urich tag")
        .get(0);
    assign_tag(client, ben_tag, Some(issue_b), None).await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("initial review");

    let reviews: Vec<i64> = client
        .query(
            "SELECT r.id FROM public.fact_tag_copy_reviews r \
             JOIN public.tags t ON t.id = r.tag_id \
             WHERE t.name = 'character:Ben Urich' ORDER BY r.id",
            &[],
        )
        .await
        .expect("Ben Urich review rows")
        .into_iter()
        .map(|row| row.get(0))
        .collect();
    assert_eq!(reviews.len(), 2, "two assignments produce two review rows");

    let gcd = "gcd:character:4000-701:ben-urich";
    for review in &reviews {
        exec(
            client,
            "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = $1 WHERE id = $2",
            &[&gcd, review],
        )
        .await;
    }
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after provenance");
    assert_eq!(reason_count(client, "ready").await, 2);

    let tags_before = tag_snapshot(client).await;
    let barrier = Arc::new(Barrier::new(reviews.len()));
    let mut tasks = Vec::new();
    for review in reviews {
        let sibling = f.connect_another().await;
        let barrier = Arc::clone(&barrier);
        let admin = f.admin_user;
        let gcd = gcd.to_owned();
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            sibling
                .execute("SELECT public.facts_from_tags_review()", &[])
                .await
                .expect("concurrent review");
            sibling
                .query_one(
                    "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
                    &[&review, &admin, &gcd],
                )
                .await
                .map(|row| row.get::<_, i64>(0))
        }));
    }
    let mut copied_facts = Vec::new();
    let mut refusals = Vec::new();
    for task in tasks {
        match task.await.expect("sibling writer task") {
            Ok(fact_id) => copied_facts.push(fact_id),
            Err(err) => refusals.push(err),
        }
    }
    // Sibling copy transactions serialize on the review advisory lock. The
    // first creates the shared fact and records 'copied'; the second sees the
    // existing fact on its refreshed review and cleanly refuses with the
    // domain 'already_in_facts' reason rather than deadlocking, violating a
    // constraint, or overwriting the first copy's audit record.
    assert_eq!(copied_facts.len(), 1, "one sibling copy wins");
    assert_eq!(refusals.len(), 1, "the sibling for the same fact refuses");
    assert_eq!(sqlstate_of(&refusals[0]), "P0001", "{:?}", refusals[0]);
    assert!(
        format!("{:?}", refusals[0]).contains("already_in_facts"),
        "{:?}",
        refusals[0]
    );
    let ben_fact: i64 = scalar_i64(
        client,
        "SELECT f.id FROM public.facts f \
         JOIN public.entities e ON e.id = f.entity_id \
         WHERE e.normalized_name = 'ben urich'",
        &[],
    )
    .await;
    assert_eq!(
        copied_facts[0], ben_fact,
        "copy produced the one shared fact"
    );
    assert_eq!(
        count(
            client,
            "SELECT COUNT(*) FROM public.facts f \
             JOIN public.entities e ON e.id = f.entity_id \
             WHERE e.normalized_name = 'ben urich'",
            &[]
        )
        .await,
        1,
        "sibling copies share one fact row"
    );
    // A subsequent refresh derives 'already_in_facts' for the second row
    // now that the shared fact exists.
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("final review");
    assert_eq!(reason_count(client, "copied").await, 1);
    let ben_reasons: Vec<(i64, String)> = client
        .query(
            "SELECT r.id, r.reason FROM public.fact_tag_copy_reviews r \
             JOIN public.tags t ON t.id = r.tag_id \
             WHERE t.name = 'character:Ben Urich' ORDER BY r.id",
            &[],
        )
        .await
        .expect("ben reasons")
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        reason_count(client, "already_in_facts").await,
        2,
        "ben review reasons: {ben_reasons:?}"
    );
    assert_eq!(tag_snapshot(client).await, tags_before);

    f.cleanup().await;
}
