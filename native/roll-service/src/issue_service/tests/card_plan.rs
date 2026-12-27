use crate::{issue_service::card_sql, test_support::index_path::assert_index_path};

#[tokio::test]
async fn single_and_batch_card_readers_have_index_paths() {
    let (mut client, _guard) = super::roll_offer_fixture()
        .await
        .expect("local canonical test database");
    let owner = 1i32;
    let guarded = [
        "issues",
        "threads",
        "events",
        "issue_external_identity_mappings",
        "external_identities",
    ];
    assert_index_path(
        &mut client,
        &card_sql::single(),
        &[&101i32, &owner],
        &guarded,
    )
    .await
    .expect("single owned issue card");
    // The group includes two owned threads and a foreign ID, as a client can.
    let requested = vec![101i32, 102, 201, 601];
    assert_index_path(
        &mut client,
        &card_sql::batch(),
        &[&owner, &requested],
        &guarded,
    )
    .await
    .expect("bounded owner-scoped batch");
}
