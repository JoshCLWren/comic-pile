#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #7577 DB-backed checks for `U1797860157__comicvine_normalize_and_backfill`:
//! the backfill fills the ComicVine typed tables from every stored JSON
//! shape, a second run changes nothing, the write trigger keeps the typed
//! rows in step with `metadata_json`, and a row that cannot map is skipped
//! without stopping the migration.

#[path = "support/comicvine_normalize_boundaries.rs"]
mod boundaries;
#[path = "support/comicvine.rs"]
mod comicvine;
#[path = "support/migration_files.rs"]
mod migration_files;

use comicvine::Scratch;
use migration_files::all_migrations;
use tokio_postgres::Client;

const NORMALIZE: i32 = 1797860157;

/// One identity per stored JSON shape seen in production, written before
/// the migration runs.
const SEED: &str = r#"
    INSERT INTO external_identities
        (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
    VALUES
        -- Top-level fields, a creator list and a person list that repeat a
        -- credit, and one list of each entity kind.
        (97577001, 'comicvine', 'issue', '4000-97577001', '{
            "id": 97577001, "name": " First ", "issue_number": "1",
            "volume_id": 5001, "volume": {"id": 9999},
            "store_date": "2020-01-08", "cover_date": "2020-03-01",
            "image_url": "https://cv.example/top.jpg",
            "site_detail_url": "https://cv.example/issue/97577001",
            "description": "<p>One</p>",
            "creator_credits": [
                {"id": 11, "name": "Ann Writer", "role": "Writer, Artist",
                 "site_detail_url": "https://cv.example/person/11"},
                {"name": "No Id", "role": "writer"},
                {"id": 12, "name": "  ", "role": "colorist"}
            ],
            "person_credits": [
                {"id": 11, "name": "Ann Writer", "role": "writer"},
                {"id": 13, "name": "Bo Letters", "role": "letterer, "}
            ],
            "character_credits": [{"id": 21, "name": "Hero"}],
            "team_credits": [{"id": 31, "name": "Squad"}],
            "story_arc_credits": [{"id": 41, "name": "Arc"}],
            "location_credits": [{"id": 51, "name": "City"}]
        }'::json, NOW(), NOW()),
        -- Only the raw provider payload, an unsafe first image size, an
        -- invalid cover date and a credit with no role.
        (97577002, 'comicvine', 'issue', '97577002', '{
            "raw_provider_payload": {
                "name": "Raw", "issue_number": "2", "volume": {"id": 5002},
                "cover_date": "2020-13-45", "store_date": "2021-02-03",
                "image": {"original_url": "javascript:alert(1)",
                          "super_url": "https://cv.example/raw-super.jpg"},
                "person_credits": [{"id": 14, "name": "Cy Draw"}],
                "characters": [{"id": 21, "name": "Hero",
                                "site_detail_url": "https://cv.example/char/21"}]
            }
        }'::json, NOW(), NOW()),
        -- No metadata at all.
        (97577003, 'comicvine', 'issue', '4000-97577003', '{}'::json, NOW(), NOW()),
        -- A volume object with a text id, and `primary_image` ahead of the
        -- image sizes and `cover_image_url`.
        (97577004, 'comicvine', 'issue', '4000-97577004', '{
            "volume": {"id": "5003", "name": "Text Id"},
            "primary_image": "https://cv.example/primary.jpg",
            "image": {"medium_url": "https://cv.example/medium.jpg"},
            "cover_image_url": "https://cv.example/fallback.jpg",
            "store_date": "not a date"
        }'::json, NOW(), NOW()),
        -- JSON null as the whole document.
        (97577005, 'comicvine', 'issue', '4000-97577005', 'null'::json, NOW(), NOW()),
        -- A volume with text start year and a publisher object.
        (97577101, 'comicvine', 'series', '4050-97577101', '{
            "name": "Saga", "start_year": "2012", "count_of_issues": 66,
            "publisher": {"id": 31, "name": "Image"},
            "image": {"original_url": "https://cv.example/saga.jpg"},
            "site_detail_url": "https://cv.example/volume/97577101"
        }'::json, NOW(), NOW()),
        -- A volume with a number start year, flat publisher fields and a
        -- publisher text.
        (97577102, 'comicvine', 'series', '97577102', '{
            "name": "Old", "start_year": 1999, "publisher_id": "32",
            "publisher": "Dark Horse", "image_url": "https://cv.example/old.jpg"
        }'::json, NOW(), NOW()),
        -- Another provider: never copied.
        (97577201, 'metron', 'issue', 'm-97577201', '{"name": "Metron"}'::json, NOW(), NOW());
"#;

async fn migrate_to(client: &mut Client, below: Option<i32>) -> Vec<i32> {
    use refinery::Runner;
    let all = all_migrations();
    let chosen: Vec<refinery::Migration> = all
        .iter()
        .filter(|migration| below.is_none_or(|limit| migration.version() < limit))
        .cloned()
        .collect();
    let mut runner = Runner::new(&chosen);
    runner.set_migration_table_name("public.refinery_schema_history");
    let report = runner.run_async(client).await;
    client.batch_execute("RESET ALL").await.unwrap();
    report
        .unwrap()
        .applied_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect()
}

async fn text(client: &Client, sql: &str) -> Option<String> {
    client
        .query_opt(sql, &[])
        .await
        .unwrap()
        .and_then(|row| row.get(0))
}

/// Every typed row as text, without the refresh time, in a fixed order.
async fn snapshot(client: &Client) -> String {
    let mut parts = Vec::new();
    for table in [
        "comicvine_issues",
        "comicvine_volumes",
        "comicvine_entities",
        "comicvine_issue_entities",
    ] {
        let rows = text(
            client,
            &format!(
                "SELECT COALESCE(string_agg(row_text, E'\\n' ORDER BY row_text), '')
                 FROM (SELECT (to_jsonb(t) - 'refreshed_at')::text AS row_text
                       FROM {table} t) AS rows"
            ),
        )
        .await
        .unwrap_or_default();
        parts.push(format!("{table}:\n{rows}"));
    }
    parts.join("\n")
}

async fn issue(client: &Client, id: i32) -> Option<String> {
    text(
        client,
        &format!(
            "SELECT concat_ws(' | ', comicvine_id, volume_comicvine_id, issue_number,
                              name, cover_date, store_date, cover_image_url)
             FROM comicvine_issues WHERE external_identity_id = {id}"
        ),
    )
    .await
}

async fn links(client: &Client, id: i32) -> String {
    text(
        client,
        &format!(
            "SELECT COALESCE(string_agg(kind || ':' || comicvine_id || ':' || COALESCE(role, '-'),
                                        ' ' ORDER BY kind, comicvine_id, role), '')
             FROM comicvine_issue_entities WHERE issue_external_identity_id = {id}"
        ),
    )
    .await
    .unwrap_or_default()
}

#[tokio::test]
async fn backfill_maps_every_stored_shape_and_a_rerun_changes_nothing() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_to(&mut client, Some(NORMALIZE)).await;
    client.batch_execute(SEED).await.unwrap();
    let applied = migrate_to(&mut client, None).await;
    assert!(
        applied.contains(&NORMALIZE),
        "the normalize migration applies on the previous schema"
    );

    assert_eq!(
        issue(&client, 97577001).await.as_deref(),
        Some("97577001 | 5001 | 1 | First | 2020-03-01 | 2020-01-08 | https://cv.example/top.jpg"),
        "top-level fields win, and volume_id wins over volume.id"
    );
    assert_eq!(
        issue(&client, 97577002).await.as_deref(),
        Some("97577002 | 5002 | 2 | Raw | 2021-02-03 | https://cv.example/raw-super.jpg"),
        "raw payload fields fill in; an invalid date and an unsafe image are skipped"
    );
    assert_eq!(
        issue(&client, 97577003).await.as_deref(),
        Some("97577003"),
        "an identity with no metadata still gets its row"
    );
    assert_eq!(
        issue(&client, 97577004).await.as_deref(),
        Some("97577004 | 5003 | https://cv.example/primary.jpg"),
        "a text volume id maps, primary_image comes before the image sizes"
    );
    assert_eq!(issue(&client, 97577005).await.as_deref(), Some("97577005"));
    assert_eq!(
        issue(&client, 97577201).await,
        None,
        "other providers are not copied"
    );

    assert_eq!(
        links(&client, 97577001).await,
        "person:11:artist person:11:writer person:13:letterer character:21:- \
         team:31:- story_arc:41:- location:51:-",
        "roles split on commas and lower case; repeats, blank pieces and \
         entries without an id or a name are dropped"
    );
    assert_eq!(links(&client, 97577002).await, "person:14:- character:21:-");
    assert_eq!(
        text(
            &client,
            "SELECT name || ' ' || COALESCE(site_url, '-') FROM comicvine_entities
             WHERE kind = 'character' AND comicvine_id = 21"
        )
        .await
        .as_deref(),
        Some("Hero https://cv.example/char/21"),
        "one entity row per ComicVine id keeps the known link"
    );

    assert_eq!(
        text(
            &client,
            "SELECT string_agg(concat_ws(' | ', comicvine_id, name, start_year,
                                         publisher_comicvine_id, publisher_name,
                                         issue_count, image_url),
                               E'\n' ORDER BY comicvine_id)
             FROM comicvine_volumes WHERE comicvine_id >= 97577000"
        )
        .await
        .as_deref(),
        Some(
            "97577101 | Saga | 2012 | 31 | Image | 66 | https://cv.example/saga.jpg\n\
             97577102 | Old | 1999 | 32 | Dark Horse | https://cv.example/old.jpg"
        ),
        "volumes map text and number years and every publisher shape"
    );

    // Drive parity from the fixture archive: a missing typed row must fail,
    // including a row whose four legacy answers are all empty.
    let rows = client
        .query(include_str!("support/comicvine_fixture_parity.sql"), &[])
        .await
        .unwrap();
    assert_eq!(rows.len(), 5, "every fixture issue participates");
    for row in rows {
        let id: i32 = row.get(0);
        assert!(row.get::<_, bool>(1), "missing typed issue {id}");
        assert_eq!(
            row.get::<_, String>(2),
            row.get::<_, String>(3),
            "legacy vs typed: {id}"
        );
    }

    let before = snapshot(&client).await;
    let unmapped: i64 = client
        .query_one(
            "SELECT count(*) FILTER (WHERE NOT comicvine_normalize(id))
             FROM external_identities ORDER BY 1",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(unmapped, 0);
    assert_eq!(snapshot(&client).await, before, "a second run is a no-op");

    // The migration changes no row of the archive.
    assert_eq!(
        text(
            &client,
            "SELECT metadata_json::text FROM external_identities WHERE id = 97577201"
        )
        .await
        .as_deref(),
        Some(r#"{"name": "Metron"}"#)
    );
    db.drop_database().await;
}

#[tokio::test]
async fn the_write_trigger_keeps_typed_rows_in_step() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_to(&mut client, None).await;
    client.batch_execute(SEED).await.unwrap();
    assert_eq!(
        issue(&client, 97577001)
            .await
            .map(|row| row.starts_with("97577001 | 5001 | 1 | First")),
        Some(true),
        "an insert fills the typed rows"
    );

    client
        .batch_execute(
            r#"UPDATE external_identities
               SET metadata_json = '{"name": "Renamed", "store_date": "2021-02-03",
                                     "character_credits": [{"id": 22, "name": "Villain"}]}'
               WHERE id = 97577001"#,
        )
        .await
        .unwrap();
    assert_eq!(
        issue(&client, 97577001).await.as_deref(),
        Some("97577001 | Renamed | 2021-02-03")
    );
    assert_eq!(
        links(&client, 97577001).await,
        "character:22:-",
        "a metadata write replaces the old links"
    );

    // A second identity with the same ComicVine id never stops the write.
    client
        .batch_execute(
            "INSERT INTO external_identities
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (97577006, 'comicvine', 'issue', '97577001', '{}'::json, NOW(), NOW()),
                    (97577007, 'comicvine', 'issue', 'not-an-id', '{}'::json, NOW(), NOW())",
        )
        .await
        .unwrap();
    assert_eq!(issue(&client, 97577006).await, None);
    assert_eq!(issue(&client, 97577007).await, None);

    client
        .batch_execute("UPDATE external_identities SET provider = 'metron' WHERE id = 97577002")
        .await
        .unwrap();
    assert_eq!(
        issue(&client, 97577002).await,
        None,
        "a provider change clears the rows"
    );
    assert_eq!(links(&client, 97577002).await, "");

    client
        .batch_execute("DELETE FROM external_identities WHERE id IN (97577001, 97577101)")
        .await
        .unwrap();
    assert_eq!(issue(&client, 97577001).await, None);
    assert_eq!(
        text(
            &client,
            "SELECT count(*)::text FROM comicvine_volumes WHERE external_identity_id = 97577101"
        )
        .await
        .as_deref(),
        Some("0"),
        "deleting an identity removes its typed rows"
    );
    db.drop_database().await;
}

#[tokio::test]
async fn a_row_that_cannot_map_is_skipped_and_the_older_identity_keeps_its_id() {
    let db = Scratch::create().await;
    let mut client = db.client().await;
    migrate_to(&mut client, Some(NORMALIZE)).await;
    client
        .batch_execute(
            "INSERT INTO external_identities
                 (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES (97577301, 'comicvine', 'issue', 'cv-abc', '{}'::json, NOW(), NOW()),
                    (97577302, 'comicvine', 'issue', '97577399', '{\"name\": \"Older\"}'::json, NOW(), NOW()),
                    (97577303, 'comicvine', 'issue', '4000-97577399', '{\"name\": \"Newer\"}'::json, NOW(), NOW())",
        )
        .await
        .unwrap();

    let applied = migrate_to(&mut client, None).await;
    assert!(
        applied.contains(&NORMALIZE),
        "a row that cannot map never stops the migration"
    );
    assert_eq!(issue(&client, 97577301).await, None);
    assert_eq!(
        issue(&client, 97577302).await.as_deref(),
        Some("97577399 | Older"),
        "the older identity owns the ComicVine id"
    );
    assert_eq!(issue(&client, 97577303).await, None);
    assert_eq!(
        text(
            &client,
            "SELECT metadata_json::text FROM external_identities WHERE id = 97577303"
        )
        .await
        .as_deref(),
        Some(r#"{"name": "Newer"}"#),
        "the skipped identity keeps its JSON"
    );
    db.drop_database().await;
}
