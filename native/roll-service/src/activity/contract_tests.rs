//! Contract tests for the handler-registered activity operation (#6764).

use super::tests::{all_pages, seeded_state};
use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("activity OpenAPI")
}

#[test]
fn handler_registration_is_the_activity_contract() {
    let document = document();
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.keys().collect::<Vec<_>>(), ["/api/v2/activity"]);
    let item = paths["/api/v2/activity"].as_object().expect("path item");
    assert_eq!(item.keys().collect::<Vec<_>>(), ["get"]);

    let operation = &item["get"];
    assert_eq!(operation["operationId"], "list_activity");
    assert_eq!(operation["tags"], json!(["activity"]));
    assert_eq!(operation["security"], json!([{"HTTPBearer": []}]));
    let responses = operation["responses"].as_object().expect("responses");
    assert_eq!(
        responses.keys().map(String::as_str).collect::<Vec<_>>(),
        ["200", "400", "401", "503"]
    );
    assert_eq!(
        responses["200"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ActivityResponse"
    );
    for status in ["400", "401"] {
        assert_eq!(
            responses[status]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ErrorBody",
            "{status}"
        );
    }
    assert!(responses["503"].get("content").is_none());
}

#[test]
fn query_parameters_come_from_the_extracted_struct() {
    let document = document();
    let params = document["paths"]["/api/v2/activity"]["get"]["parameters"]
        .as_array()
        .expect("activity query parameters");
    let names: Vec<&str> = params.iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "limit",
            "page_token",
            "q",
            "series",
            "type",
            "date_from",
            "date_to",
            "timezone"
        ],
        "the legacy cursor alias stays unpublished"
    );
    for param in params {
        assert_eq!(param["in"], "query", "{param}");
        assert_ne!(param["required"], true, "{param}");
    }
    let event_type = params.iter().find(|p| p["name"] == "type").expect("type");
    assert!(
        event_type["schema"]
            .to_string()
            .contains("ActivityTypeFilter"),
        "type must publish the reader-visible enum: {event_type}"
    );
}

#[test]
fn always_serialized_optional_fields_are_required_and_nullable() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    let required = |name: &str| -> Vec<String> {
        serde_json::from_value(schemas[name]["required"].clone()).expect("required list")
    };
    let page = required("ActivityResponse");
    for field in [
        "activities",
        "events",
        "items",
        "next_page_token",
        "next_cursor",
    ] {
        assert!(
            page.contains(&field.to_string()),
            "ActivityResponse.{field}"
        );
    }
    let row = required("ActivityItem");
    for field in [
        "event_id",
        "type",
        "timestamp",
        "die_before",
        "die_after",
        "rating",
        "issue_id",
        "thread_id",
        "thread_title",
        "issue_number",
    ] {
        assert!(row.contains(&field.to_string()), "ActivityItem.{field}");
    }
    // Required alone does not type a null for generated clients: every
    // always-serialized nullable field must publish "null" in its type array.
    for (schema, fields) in [
        (
            "ActivityItem",
            vec![
                "die_before",
                "die_after",
                "rating",
                "issue_id",
                "thread_id",
                "thread_title",
                "issue_number",
            ],
        ),
        ("ActivityResponse", vec!["next_page_token", "next_cursor"]),
    ] {
        for field in fields {
            let property = &schemas[schema]["properties"][field];
            let types = property["type"].as_array().unwrap_or_else(|| {
                panic!("{schema}.{field} must publish a type array: {property}")
            });
            assert!(
                types.iter().any(|value| value == "null"),
                "{schema}.{field} type array must include \"null\": {property}"
            );
        }
    }
    // Serde writes every field, so a value the schema publishes as required
    // must be present in a real page body as well.
    let body = serde_json::to_value(ActivityResponse {
        activities: Vec::new(),
        events: Vec::new(),
        items: Vec::new(),
        next_page_token: None,
        next_cursor: None,
    })
    .unwrap();
    assert_eq!(body["next_page_token"], Value::Null);
    assert!(body.as_object().unwrap().contains_key("next_cursor"));
}

#[test]
fn activity_item_never_serializes_session_id() {
    // #3230 bridge retirement: the response shape carries no session_id, in
    // either the serialized item or the published ActivityItem schema.
    let item = ActivityItem {
        event_id: 1,
        event_type: "roll".into(),
        timestamp: "2026-01-01T00:00:00Z".into(),
        die_before: None,
        die_after: None,
        rating: None,
        issue_id: None,
        thread_id: None,
        thread_title: None,
        issue_number: None,
    };
    let value = serde_json::to_value(&item).unwrap();
    assert!(value.get("session_id").is_none(), "{value}");
    let document = document();
    let properties = document["components"]["schemas"]["ActivityItem"]["properties"]
        .as_object()
        .expect("ActivityItem schema properties");
    assert!(!properties.contains_key("session_id"));
}

#[test]
fn malformed_cursors_are_rejected_before_sql() {
    use base64::Engine as _;
    let token = |value: serde_json::Value| {
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_string())
    };
    let rejected = [
        "%%%not-base64".to_string(),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("not json"),
        token(json!([1, 2, 3])),
        token(json!({"id": 1, "s": 0})),
        token(json!({"t": 1, "s": 0})),
        token(json!({"t": 1, "id": 1})),
        token(json!({"t": "2026-11-08T10:01:54Z", "id": 1, "s": 0})),
        token(json!({"t": i64::MAX, "id": 1, "s": 0})),
        token(json!({"t": 1, "id": i64::from(i32::MAX) + 1, "s": 0})),
        token(json!({"t": 1, "id": 0, "s": 0})),
        token(json!({"t": 1, "id": 1, "s": 2})),
        token(json!({"t": 1, "id": 1, "s": 0, "extra": true})),
        token(json!({"ts": "2026-11-08T10:01:54Z", "id": 1})),
    ];
    for value in rejected {
        assert!(
            matches!(parse_cursor(&value), Err(ApiError::BadRequest(_))),
            "{value} must be rejected"
        );
    }
}

#[tokio::test]
async fn business_rejections_serialize_as_the_documented_error_body() {
    use axum::response::IntoResponse;
    let response = bad_cursor().into_response();
    assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body, json!({"detail": "Invalid activity page token"}));
}

#[tokio::test]
async fn reading_mode_storage_events_never_appear_in_activity() {
    // #4350: reading_mode events are internal mode storage, excluded from
    // activity primaries; a normal roll event still appears.
    let (state, _db) = seeded_state(
        r#"
            INSERT INTO users (id, username) VALUES (1, 'reader-1');
            INSERT INTO threads
                (id, user_id, title, issues_remaining, status,
                 queue_position, total_issues, reading_progress)
            VALUES (10, 1, 'Saga', 3, 'active', 1, 12, '25%');
            INSERT INTO issues (id, thread_id, issue_number, status, created_at, position)
            VALUES (100, 10, '1', 'unread', now(), 1);
            INSERT INTO events (id, type, timestamp, user_id, selected_thread_id,
                                issue_id, issue_number, die, result)
            VALUES (1, 'roll', '2026-11-08 15:42:35.000+00', 1, 10, 100, '1', 6, 2);
            INSERT INTO events (id, type, timestamp, user_id, context)
            VALUES (2, 'reading_mode', '2026-11-08 16:00:00.000+00', 1,
                    '{"bandwidth":"deep","intent":"explore","source":"manual","suggested":false}'::json);
            "#,
    )
    .await;
    let items = all_pages(&state, 1, 10).await;
    assert_eq!(
        items
            .iter()
            .map(|item| item.event_type.as_str())
            .collect::<Vec<_>>(),
        vec!["roll"]
    );
}

#[tokio::test]
async fn index_path_activity_feed_avoids_sequential_event_and_thread_scans() {
    let state = crate::test_support::test_state(1)
        .await
        .expect("local test database");
    let mut conn = crate::db::checkout(&state).await.expect("connection");
    let filters = ActivityFilters::default();
    crate::test_support::index_path::assert_index_path(
        &mut conn,
        ACTIVITY_PAGE_SQL,
        &[
            &1i32,
            &None::<DateTime<Utc>>,
            &None::<i32>,
            &(DEFAULT_LIMIT + 2),
            &filters.search,
            &filters.series,
            &filters.event_type,
            &filters.date_from,
            &filters.date_to,
            &filters.timezone,
        ],
        &["events", "threads"],
    )
    .await
    .unwrap();
}
