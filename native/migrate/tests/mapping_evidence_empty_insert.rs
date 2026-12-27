#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7940: the cheaper empty initial evidence write preserves typed parity.
#[path = "support/comicvine.rs"]
mod comicvine;

use comicvine::Scratch;

#[tokio::test]
async fn empty_issue_mapping_insert_and_later_updates_preserve_evidence() {
    let db = Scratch::create_migrated().await;
    let client = db.client().await;
    client
        .batch_execute(include_str!(
            "fixtures/mapping_evidence_empty_insert_7940.sql"
        ))
        .await
        .unwrap();
    db.drop_database().await;
}
