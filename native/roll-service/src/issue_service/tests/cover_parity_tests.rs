//! Parity for #7874: issue cards read the typed
//! `comicvine_issues.cover_image_url` column, and every metadata key variant
//! the JSON extraction used to resolve still returns the same cover URL.

use super::*;

/// One metadata fixture per cover key variant, in precedence order groups:
/// direct keys, image sizes, raw provider payload, the `cover_image_url`
/// fallback, unsafe values falling through, and trimmed/relative/data forms.
fn cover_variants() -> Vec<Value> {
    vec![
        json!({"image_url": "https://example.test/direct.jpg",
               "primary_image": "https://example.test/primary.jpg",
               "image": {"original_url": "https://example.test/original.jpg"}}),
        json!({"primary_image": "https://example.test/primary-only.jpg",
               "image": {"original_url": "https://example.test/original.jpg"}}),
        json!({"image": {"super_url": "https://example.test/super.jpg",
                         "original_url": "https://example.test/original-first.jpg",
                         "medium_url": "https://example.test/medium.jpg"}}),
        json!({"image": {"medium_url": "https://example.test/medium-only.jpg"}}),
        json!({"image": {"icon_url": "https://example.test/icon-only.jpg"}}),
        json!({"raw_provider_payload": {"image": {
            "screen_url": "https://example.test/raw-screen.jpg",
            "small_url": "https://example.test/raw-small.jpg"}}}),
        json!({"raw_provider_payload": {
            "image_url": "https://example.test/raw-direct.jpg",
            "primary_image": "https://example.test/raw-primary.jpg"}}),
        json!({"raw_provider_payload": {
            "primary_image": "https://example.test/raw-primary-only.jpg"}}),
        json!({"cover_image_url": "https://example.test/fallback.jpg"}),
        json!({"image_url": "file:///tmp/cover.jpg",
               "primary_image": "https://example.test/after-unsafe.jpg"}),
        json!({"image_url": "file:///tmp/only-unsafe.jpg"}),
        json!({"image": {"thumb_url": "  https://example.test/trimmed.jpg  "}}),
        json!({"primary_image": "/covers/relative.jpg"}),
        json!({"primary_image": "data:image/png;base64,iVBORw0KGgo="}),
        json!({}),
    ]
}

#[tokio::test]
async fn cards_return_the_json_cover_for_every_key_variant_from_the_typed_column() {
    let _admin = crate::test_support::required_test_admin_url();
    let url = crate::test_support::database_url().await;
    let state = crate::test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _db = crate::test_support::reset_for_test(&state).await;
    let (mut client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable Postgres");
    tokio::spawn(async move {
        let _ = connection.await;
    });
    client
        .batch_execute(
            "INSERT INTO users (id, username) VALUES (1, 'cover-reader');
             INSERT INTO threads
                 (id, user_id, title, status, issues_remaining,
                  reading_progress, queue_position, queue_position_is_manual,
                  is_blocked, total_issues)
             VALUES (10, 1, 'Cover run', 'active', 15, 'in_progress', 1,
                     false, false, 15);",
        )
        .await
        .expect("seed cover parity reader");

    let variants = cover_variants();
    let mut issue_ids = Vec::new();
    for (index, metadata) in variants.iter().enumerate() {
        let offset = i32::try_from(index).expect("variant index fits i32");
        let issue_id = 100 + offset;
        let identity_id = 50 + offset;
        issue_ids.push(issue_id);
        // Inserting the identity runs the normalize trigger, which fills the
        // typed comicvine_issues row from this metadata, as at import.
        client
            .execute(
                "INSERT INTO issues
                     (id, thread_id, issue_number, status, position, created_at)
                 VALUES ($1, 10, $2, 'unread', $3, now())",
                &[&issue_id, &(index + 1).to_string(), &offset],
            )
            .await
            .expect("seed parity issue");
        client
            .execute(
                "INSERT INTO external_identities
                     (id, provider, entity_type, external_id, metadata_json,
                      created_at, updated_at)
                 VALUES ($1, 'comicvine', 'issue', $2, $3, now(), now())",
                &[
                    &identity_id,
                    &format!("4000-{}", 9000 + index),
                    metadata,
                ],
            )
            .await
            .expect("seed parity identity");
        client
            .execute(
                "INSERT INTO issue_external_identity_mappings
                     (id, issue_id, external_identity_id, status, evidence_json,
                      created_at, updated_at)
                 VALUES ($1, $2, $3, 'confirmed', '{}'::json, now(), now())",
                &[&(500 + offset), &issue_id, &identity_id],
            )
            .await
            .expect("seed parity mapping");
    }

    let user = AuthenticatedUser::for_test(1);
    let batch = cards(&client, user, &issue_ids).await.unwrap();
    assert_eq!(batch.items.len(), variants.len());
    for (item, metadata) in batch.items.iter().zip(&variants) {
        assert_eq!(
            item.cover_image_url.as_deref(),
            crate::issue_cover::cover_from_metadata(metadata),
            "typed cover must match the JSON cover for {metadata}"
        );
    }
    // The single-card projection shares the same typed read.
    let tx = client.transaction().await.unwrap();
    let single = card(&tx, user, issue_ids[2]).await.unwrap();
    assert_eq!(single.cover_image_url, batch.items[2].cover_image_url);
    tx.rollback().await.unwrap();

    // Proof the card reads the typed column, not the archived JSON: changing
    // only comicvine_issues changes the card, and an unsafe typed value is
    // dropped by the shared safe-cover guard.
    client
        .execute(
            "UPDATE comicvine_issues SET cover_image_url = $1
             WHERE external_identity_id = 50",
            &[&"https://example.test/typed-only.jpg"],
        )
        .await
        .expect("rewrite typed cover");
    let typed = cards(&client, user, &[issue_ids[0]]).await.unwrap();
    assert_eq!(
        typed.items[0].cover_image_url.as_deref(),
        Some("https://example.test/typed-only.jpg")
    );
    client
        .execute(
            "UPDATE comicvine_issues SET cover_image_url = 'file:///tmp/x.jpg'
             WHERE external_identity_id = 50",
            &[],
        )
        .await
        .expect("unsafe typed cover");
    let unsafe_typed = cards(&client, user, &[issue_ids[0]]).await.unwrap();
    assert_eq!(unsafe_typed.items[0].cover_image_url, None);
}
