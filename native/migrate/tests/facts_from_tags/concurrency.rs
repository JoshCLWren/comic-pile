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
                .expect("concurrent copy")
                .get::<_, i64>(0)
        }));
    }
    let mut fact_ids = Vec::new();
    for task in tasks {
        fact_ids.push(task.await.expect("sibling writer task"));
    }
    assert_eq!(fact_ids[0], fact_ids[1], "both reviews map to one fact");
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
    let reasons: Vec<(i64, String, Option<i64>)> = client
        .query(
            "SELECT id, reason, copied_fact_id FROM public.fact_tag_copy_reviews \
             ORDER BY id",
            &[],
        )
        .await
        .expect("reasons")
        .into_iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();
    assert_eq!(
        reason_count(client, "copied").await,
        2,
        "review reasons: {reasons:?}"
    );
    assert_eq!(tag_snapshot(client).await, tags_before);

    f.cleanup().await;
}
