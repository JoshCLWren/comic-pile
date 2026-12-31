#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8325 review F1 regression: an admin-supplied GCD provenance ref survives a
//! temporary loss of the exactly-one same-kind entity match and comes back
//! with the ref intact; `facts_from_tags_copy_reviewed()` refuses a ref that
//! differs from the recorded one instead of overwriting it; the admin fields
//! are cleared only when the tag name, kind or subject actually changes.

use crate::fixture::*;
use tokio_postgres::Client;

struct ReviewFields {
    tag_name: String,
    reason: String,
    gcd_source_ref: Option<String>,
    reviewed_by_user_id: Option<i32>,
    reviewed_at_set: bool,
    unique_entity_id: Option<i64>,
    copied_fact_id: Option<i64>,
}

async fn review_fields(client: &Client, review: i64) -> ReviewFields {
    let row = client
        .query_one(
            "SELECT tag_name, reason, gcd_source_ref, reviewed_by_user_id, \
             reviewed_at IS NOT NULL, unique_entity_id, copied_fact_id \
             FROM public.fact_tag_copy_reviews WHERE id = $1",
            &[&review],
        )
        .await
        .expect("review row");
    ReviewFields {
        tag_name: row.get(0),
        reason: row.get(1),
        gcd_source_ref: row.get(2),
        reviewed_by_user_id: row.get(3),
        reviewed_at_set: row.get(4),
        unique_entity_id: row.get(5),
        copied_fact_id: row.get(6),
    }
}

async fn reason_of(client: &Client, review: i64) -> String {
    client
        .query_one(
            "SELECT reason FROM public.fact_tag_copy_reviews WHERE id = $1",
            &[&review],
        )
        .await
        .expect("reason")
        .get(0)
}

async fn rename_entity(client: &Client, entity: i64, display: &str, normalized: &str) {
    exec(
        client,
        "UPDATE public.entities SET display_name = $2, normalized_name = $3 \
         WHERE id = $1",
        &[&entity, &display, &normalized],
    )
    .await;
}

#[tokio::test]
async fn admin_provenance_survives_transient_match_loss_and_ref_swaps_are_refused() {
    let mut f = Fixture::new().await;
    let client = &mut f.client;

    // A dedicated global tag with exactly one same-kind entity match, assigned
    // to a catalog-mapped issue so the review resolves a catalog subject.
    let hero = insert_entity(client, "character", "Temp Hero").await;
    let tag = insert_tag(client, "character:Temp Hero", "global", None).await;
    let issue_a: i32 = client
        .query_one(
            "SELECT id FROM public.issues WHERE catalog_issue_id = $1 ORDER BY id LIMIT 1",
            &[&f.catalog_issue_a],
        )
        .await
        .expect("issue for the catalog issue")
        .get(0);
    assign_tag(client, tag, Some(issue_a), None).await;
    let tags_before = tag_snapshot(client).await;

    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review");
    let review = review_id(client, "character:Temp Hero").await;
    assert_eq!(reason_of(client, review).await, "missing_gcd_provenance");

    // The admin annotates the review with an established GCD record key.
    let gcd = "gcd:character:4000-701:temp-hero";
    exec(
        client,
        "UPDATE public.fact_tag_copy_reviews SET gcd_source_ref = $1 WHERE id = $2",
        &[&gcd, &review],
    )
    .await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after provenance");
    assert_eq!(reason_of(client, review).await, "ready");

    // The exactly-one match is temporarily lost: the annotation and the
    // reviewer state must stay on the report unchanged (F1).
    rename_entity(client, hero, "Temp Hero Renamed", "temp hero renamed").await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after lost match");
    let lost = review_fields(client, review).await;
    assert_eq!(lost.reason, "no_entity_match");
    assert_eq!(
        lost.gcd_source_ref.as_deref(),
        Some(gcd),
        "provenance survives a transient match loss"
    );
    assert_eq!(lost.unique_entity_id, None);

    // The match regains; the ref must still be there and the row copyable.
    rename_entity(client, hero, "Temp Hero", "temp hero").await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after regained match");
    assert_eq!(reason_of(client, review).await, "ready");
    assert_eq!(
        review_fields(client, review)
            .await
            .gcd_source_ref
            .as_deref(),
        Some(gcd),
        "regained match keeps the recorded provenance"
    );

    // A differing ref is refused instead of overwriting the recorded one.
    let facts_before = count(client, "SELECT COUNT(*) FROM public.facts", &[]).await;
    let refused = client
        .execute(
            "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
            &[&review, &f.admin_user, &"gcd:character:4000-701:other-hero"],
        )
        .await
        .expect_err("a differing GCD ref is refused");
    assert_eq!(sqlstate_of(&refused), "P0001", "{refused}");
    assert_eq!(
        count(client, "SELECT COUNT(*) FROM public.facts", &[]).await,
        facts_before,
        "refused copies create no facts"
    );
    let after_refusal = review_fields(client, review).await;
    assert_eq!(after_refusal.reason, "ready");
    assert_eq!(after_refusal.gcd_source_ref.as_deref(), Some(gcd));

    // The recorded ref copies successfully.
    let fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&review, &f.admin_user, &gcd],
    )
    .await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after copy");
    let copied = review_fields(client, review).await;
    assert_eq!(copied.reason, "copied");
    assert_eq!(copied.gcd_source_ref.as_deref(), Some(gcd));
    assert!(copied.reviewed_by_user_id.is_some());
    assert!(copied.reviewed_at_set);
    assert_eq!(copied.copied_fact_id, Some(fact));

    // The same transient loss on a copied row keeps the whole record, and the
    // row returns to 'copied' when the match regains (F1 round trip).
    rename_entity(client, hero, "Temp Hero Renamed", "temp hero renamed").await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after copied match lost");
    let lost_copied = review_fields(client, review).await;
    assert_eq!(lost_copied.reason, "no_entity_match");
    assert_eq!(
        lost_copied.gcd_source_ref.as_deref(),
        Some(gcd),
        "copied-row provenance survives a transient match loss"
    );
    assert!(lost_copied.reviewed_by_user_id.is_some());
    assert!(lost_copied.reviewed_at_set);
    assert_eq!(
        lost_copied.copied_fact_id,
        Some(fact),
        "the copy record survives a transient match loss"
    );

    rename_entity(client, hero, "Temp Hero", "temp hero").await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after copied match regained");
    let regained = review_fields(client, review).await;
    assert_eq!(regained.reason, "copied");
    assert_eq!(regained.gcd_source_ref.as_deref(), Some(gcd));
    assert_eq!(regained.copied_fact_id, Some(fact));

    // Review and copy never touched the tag rows or assignments.
    assert_eq!(tag_snapshot(client).await, tags_before);

    // An actual identity change (renamed tag) clears the admin fields.
    exec(
        client,
        "UPDATE public.tags SET name = 'character:Temp Hero II', \
         normalized_name = 'character:temp hero ii' WHERE id = $1",
        &[&tag],
    )
    .await;
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after tag rename");
    let renamed = review_fields(client, review).await;
    assert_eq!(renamed.tag_name, "character:Temp Hero II");
    assert_eq!(renamed.reason, "no_entity_match");
    assert_eq!(
        renamed.gcd_source_ref, None,
        "a changed tag name clears the provenance"
    );
    assert!(renamed.reviewed_by_user_id.is_none());
    assert!(!renamed.reviewed_at_set);
    assert_eq!(renamed.copied_fact_id, None);

    f.cleanup().await;
}
