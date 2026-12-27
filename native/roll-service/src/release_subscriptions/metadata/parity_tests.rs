//! #7882 parity: the typed `comicvine_volumes` read against the old JSON read.
//!
//! `json_reference` is the literal pre-#7882 projection. The test seeds one
//! series identity per key variant, lets the normalize trigger fill the typed
//! row, and compares both projections. Each accepted difference is listed with
//! its reason.

use super::provider_fields;
use crate::db;
use crate::test_support;

type Fields = (Option<String>, Option<String>, Option<i32>, Option<i32>);

/// Literal pre-#7882 `display_value` + `provider_fields`.
fn display_value(metadata: Option<&serde_json::Value>) -> serde_json::Value {
    let mut display = serde_json::Map::new();
    let Some(metadata) = metadata else {
        return serde_json::Value::Object(display);
    };
    for (target, keys) in [
        ("title", &["name", "title"][..]),
        ("publisher", &["publisher"][..]),
    ] {
        for key in keys {
            match metadata.get(*key) {
                Some(serde_json::Value::String(value)) if !value.trim().is_empty() => {
                    display.insert(
                        target.to_string(),
                        serde_json::Value::String(value.trim().to_string()),
                    );
                    break;
                }
                Some(serde_json::Value::Object(object)) if *key == "publisher" => {
                    if let Some(name) = object
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .filter(|name| !name.trim().is_empty())
                    {
                        display.insert(
                            target.to_string(),
                            serde_json::Value::String(name.trim().to_string()),
                        );
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    let start_year = metadata.get("start_year").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
    });
    if let Some(year) = start_year.and_then(|year| i32::try_from(year).ok()) {
        display.insert("start_year".to_string(), serde_json::json!(year));
    }
    let issue_count = ["count_of_issues", "issue_count"]
        .iter()
        .find_map(|key| metadata.get(*key))
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        })
        .and_then(|count| i32::try_from(count).ok());
    if let Some(count) = issue_count {
        display.insert("issue_count".to_string(), serde_json::json!(count));
    }
    serde_json::Value::Object(display)
}

fn json_reference(metadata: Option<&serde_json::Value>) -> Fields {
    let display = display_value(metadata);
    (
        display["title"].as_str().map(str::to_string),
        display["publisher"].as_str().map(str::to_string),
        display["start_year"].as_i64().and_then(|y| i32::try_from(y).ok()),
        display["issue_count"].as_i64().and_then(|c| i32::try_from(c).ok()),
    )
}

/// (identity id, metadata JSON, accepted difference or None).
const VARIANTS: &[(i32, &str, Option<&str>)] = &[
    (978801, r#"{"name":"Saga","publisher":{"name":"Image"},"start_year":"2012","count_of_issues":54}"#, None),
    (978802, r#"{"name":"  Paper Girls  ","publisher":"Image","start_year":2015,"count_of_issues":"30"}"#, None),
    (978803, r#"{"name":"Hawkeye","publisher":{"name":"  "},"start_year":" 2012 "}"#, None),
    (978804, r#"{}"#, None),
    (978805, r#"{"name":"","publisher":{}}"#, None),
    // The import writes `publisher_name`; the old read ignored it. Production:
    // 243 of 856 confirmed series now show their publisher.
    (978806, r#"{"name":"Daredevil","publisher_name":"Marvel"}"#, Some("publisher_name")),
    // Fallback keys that the import never fills. Production: 0 rows differ.
    (978807, r#"{"title":"Only Title"}"#, Some("title fallback")),
    (978808, r#"{"name":"X","issue_count":12}"#, Some("issue_count fallback")),
    (978809, r#"{"name":"Y","start_year":"1990.0"}"#, Some("decimal year")),
    (978810, r#"{"name":"Z","start_year":-5,"count_of_issues":-1}"#, Some("negative numbers")),
];

#[tokio::test]
async fn typed_volume_fields_match_the_json_read_for_every_key_variant() {
    let state = test_support::test_state(1)
        .await
        .expect("RUST_ROLL_TEST_DATABASE_URL is required");
    let _guard = test_support::reset_for_test(&state).await;
    let conn = db::checkout(&state).await.expect("parity connection");
    for (id, metadata, _) in VARIANTS {
        conn.execute(
            "INSERT INTO external_identities
               (id, provider, entity_type, external_id, metadata_json, created_at, updated_at)
             VALUES ($1::int, 'comicvine', 'series', '4050-' || $1::int, $2::text::json, NOW(), NOW())",
            &[id, metadata],
        )
        .await
        .expect("seed series identity");
    }
    let mut accepted = Vec::new();
    for (id, metadata, difference) in VARIANTS {
        let row = conn
            .query_one(
                "SELECT ei.metadata_json, cv.name, cv.publisher_name, cv.start_year, cv.issue_count
                 FROM external_identities ei
                 LEFT JOIN comicvine_volumes cv ON cv.external_identity_id = ei.id
                 WHERE ei.id = $1",
                &[id],
            )
            .await
            .expect("read both projections");
        let json: Option<serde_json::Value> = row.get(0);
        let old = json_reference(json.as_ref());
        let new = provider_fields(row.get(1), row.get(2), row.get(3), row.get(4));
        match difference {
            None => assert_eq!(new, old, "identity {id} {metadata}"),
            Some(reason) => {
                assert_ne!(new, old, "identity {id} no longer differs: {reason}");
                accepted.push((*id, new));
            }
        }
    }
    let s = |v: &str| Some(v.to_string());
    assert_eq!(
        accepted,
        vec![
            (978806, (s("Daredevil"), s("Marvel"), None, None)),
            (978807, (None, None, None, None)),
            (978808, (s("X"), None, None, None)),
            (978809, (s("Y"), None, Some(1990), None)),
            (978810, (s("Z"), None, None, None)),
        ]
    );
}
