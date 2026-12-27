//! DB test for the typed volume-year read (#7918).

use super::*;

/// The volume year comes from the typed `comicvine_volumes.start_year`
/// column that the normalize trigger fills (#7918).
#[tokio::test]
async fn volume_years_read_the_typed_start_year() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = crate::test_support::reset_for_test(&state).await;
    let connection = db::checkout(&state).await.expect("test connection");
    connection
        .batch_execute(
            r#"
            INSERT INTO external_identities
                (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
            VALUES
                (7918, 'comicvine', 'series', '4050-79181', '{"start_year": 1981}'::json, NOW(), NOW()),
                (7919, 'comicvine', 'series', '79182', '{"start_year": "1999"}'::json, NOW(), NOW()),
                (7920, 'comicvine', 'series', '79183', '{"year": 2001}'::json, NOW(), NOW()),
                (7921, 'comicvine', 'series', '79184', '{"start_year": 12}'::json, NOW(), NOW()),
                (7922, 'comicvine', 'series', 'cv-79185', '{"start_year": 1990}'::json, NOW(), NOW());
            "#,
        )
        .await
        .expect("seed series identities");
    let keys: BTreeSet<String> = [
        "comicvine:79181",
        "comicvine:79182",
        "comicvine:79183",
        "comicvine:79184",
        "comicvine:cv-79185",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let years = load_volume_years(&connection, &keys)
        .await
        .expect("load volume years");
    assert_eq!(
        years,
        HashMap::from([
            ("comicvine:79181".to_string(), 1981),
            ("comicvine:79182".to_string(), 1999),
        ])
    );
}
