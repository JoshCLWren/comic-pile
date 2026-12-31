#![allow(clippy::unwrap_used, clippy::expect_used)]

//! #8325 review blocker: `reviewed_by_user_id` and `copied_fact_id` are
//! ON DELETE SET NULL, so deleting the reviewer or the copied fact must null
//! that id and keep the review/copy timestamps and GCD ref as the audit
//! record. The shape checks must not turn those deletions into errors, and a
//! later review refresh (and re-copy) must still work on the nulled row.

use crate::fixture::*;
use tokio_postgres::Client;

struct CopyFields {
    reason: String,
    gcd_source_ref: Option<String>,
    reviewed_by_user_id: Option<i32>,
    reviewed_at_set: bool,
    copied_fact_id: Option<i64>,
    copied_at_set: bool,
}

async fn copy_fields(client: &Client, review: i64) -> CopyFields {
    let row = client
        .query_one(
            "SELECT reason, gcd_source_ref, reviewed_by_user_id, \
             reviewed_at IS NOT NULL, copied_fact_id, copied_at IS NOT NULL \
             FROM public.fact_tag_copy_reviews WHERE id = $1",
            &[&review],
        )
        .await
        .expect("review row");
    CopyFields {
        reason: row.get(0),
        gcd_source_ref: row.get(1),
        reviewed_by_user_id: row.get(2),
        reviewed_at_set: row.get(3),
        copied_fact_id: row.get(4),
        copied_at_set: row.get(5),
    }
}

#[tokio::test]
async fn deleting_reviewer_and_copied_fact_nulls_ids_and_keeps_audit_record() {
    let mut f = Fixture::new().await;
    let client = &mut f.client;

    // A dedicated admin reviewer with no other rows referencing it, so the
    // only thing its deletion can touch is the review row's SET NULL FK.
    let reviewer: i32 = client
        .query_one(
            "INSERT INTO public.users (username, is_admin) \
             VALUES ('facts-reviewer', true) RETURNING id",
            &[],
        )
        .await
        .expect("reviewer user")
        .get(0);

    // Annotate an unambiguous match with GCD provenance, re-run review so it
    // reaches 'ready', then copy it as the dedicated reviewer.
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review");
    let review = review_id(client, "character:Ben Urich").await;
    let gcd = "gcd:character:4000-701:ben-urich";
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
    assert_eq!(copy_fields(client, review).await.reason, "ready");

    let fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&review, &reviewer, &gcd],
    )
    .await;
    let copied = copy_fields(client, review).await;
    assert_eq!(copied.reason, "copied");
    assert_eq!(copied.reviewed_by_user_id, Some(reviewer));
    assert!(copied.reviewed_at_set);
    assert_eq!(copied.copied_fact_id, Some(fact));
    assert!(copied.copied_at_set);

    // Deleting the reviewer after the copy nulls reviewed_by_user_id and
    // keeps reviewed_at, the copied fact, copied_at and the GCD ref. This
    // used to violate both shape checks and fail the delete.
    exec(
        client,
        "DELETE FROM public.users WHERE id = $1",
        &[&reviewer],
    )
    .await;
    let reviewer_gone = copy_fields(client, review).await;
    assert_eq!(reviewer_gone.reviewed_by_user_id, None);
    assert!(
        reviewer_gone.reviewed_at_set,
        "review timestamp survives reviewer deletion"
    );
    assert_eq!(reviewer_gone.copied_fact_id, Some(fact));
    assert!(reviewer_gone.copied_at_set);
    assert_eq!(reviewer_gone.gcd_source_ref.as_deref(), Some(gcd));

    // Deleting the copied fact nulls copied_fact_id and keeps copied_at,
    // reviewed_at and the GCD ref instead of violating the copy shape.
    exec(client, "DELETE FROM public.facts WHERE id = $1", &[&fact]).await;
    let fact_gone = copy_fields(client, review).await;
    assert_eq!(fact_gone.copied_fact_id, None);
    assert!(
        fact_gone.copied_at_set,
        "copy timestamp survives copied-fact deletion"
    );
    assert_eq!(fact_gone.reviewed_by_user_id, None);
    assert!(fact_gone.reviewed_at_set);
    assert_eq!(fact_gone.gcd_source_ref.as_deref(), Some(gcd));

    // A refresh on the nulled row succeeds, preserves the audit fields, and
    // derives 'ready' again so the fact can be re-copied with the same ref.
    client
        .execute("SELECT public.facts_from_tags_review()", &[])
        .await
        .expect("review after deletions");
    let refreshed = copy_fields(client, review).await;
    assert_eq!(refreshed.reason, "ready");
    assert_eq!(refreshed.reviewed_by_user_id, None);
    assert!(refreshed.reviewed_at_set);
    assert_eq!(refreshed.copied_fact_id, None);
    assert!(refreshed.copied_at_set);
    assert_eq!(refreshed.gcd_source_ref.as_deref(), Some(gcd));

    let recopied_fact: i64 = scalar_i64(
        client,
        "SELECT public.facts_from_tags_copy_reviewed($1, $2, $3)",
        &[&review, &f.admin_user, &gcd],
    )
    .await;
    let recopied = copy_fields(client, review).await;
    assert_eq!(recopied.reason, "copied");
    assert_eq!(recopied.reviewed_by_user_id, Some(f.admin_user));
    assert_eq!(recopied.copied_fact_id, Some(recopied_fact));

    f.cleanup().await;
}
