//! Contract tests for the handler-registered reading-mode operations (#6764).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("reading-mode OpenAPI")
}

fn statuses(operation: &Value) -> Vec<&str> {
    operation["responses"]
        .as_object()
        .expect("responses")
        .keys()
        .map(String::as_str)
        .collect()
}

#[test]
fn handler_registration_is_the_reading_mode_contract() {
    let document = document();
    let paths = document["paths"].as_object().expect("paths");
    let mut operations: Vec<(String, String)> = paths
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .expect("path item")
                .keys()
                .map(move |method| (method.clone(), path.clone()))
        })
        .collect();
    operations.sort();
    assert_eq!(
        operations,
        [
            ("get", "/api/v2/reading-mode"),
            ("post", "/api/v2/reading-mode/suggestion-dismissals"),
            ("post", "/api/v2/reading-mode/suggestions"),
            ("put", "/api/v2/reading-mode"),
        ]
        .map(|(method, path)| (method.to_string(), path.to_string()))
    );
    for (method, path, operation_id, expected) in [
        (
            "get",
            "/api/v2/reading-mode",
            "get_reading_mode",
            &["200", "401", "503"][..],
        ),
        (
            "put",
            "/api/v2/reading-mode",
            "set_reading_mode",
            &["200", "400", "401", "415", "422", "503"][..],
        ),
        (
            "post",
            "/api/v2/reading-mode/suggestion-dismissals",
            "dismiss_reading_mode_suggestion",
            &["200", "401", "503"][..],
        ),
        (
            "post",
            "/api/v2/reading-mode/suggestions",
            "suggest_reading_mode",
            &["200", "401", "503"][..],
        ),
    ] {
        let operation = &document["paths"][path][method];
        assert_eq!(operation["operationId"], operation_id);
        assert_eq!(operation["tags"], json!(["reading-mode"]));
        assert_eq!(operation["security"], json!([{"HTTPBearer": []}]));
        assert_eq!(statuses(operation), expected, "{method} {path}");
        assert_eq!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ReadingModeResponse"
        );
        assert_eq!(
            operation["responses"]["401"]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ErrorBody"
        );
    }
    let put = &document["paths"]["/api/v2/reading-mode"]["put"];
    assert_eq!(
        put["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ReadingModeSetRequest"
    );
    assert_eq!(
        put["responses"]["422"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ErrorBody"
    );
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["ReadingModeSetRequest"]["required"],
        json!(["source"])
    );
    assert_eq!(
        schemas["ReadingModeResponse"]["required"],
        json!(["bandwidth", "intent", "source", "suggested"])
    );
}

#[test]
fn business_rejections_serialize_as_the_documented_error_body() {
    use axum::response::IntoResponse;
    let response =
        unprocessable("Invalid reading-mode source: 'vibes'".to_string()).into_response();
    assert_eq!(
        response.status(),
        axum::http::StatusCode::UNPROCESSABLE_ENTITY
    );
    let bytes = response_body(response);
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).expect("JSON error body"),
        json!({"detail": "Invalid reading-mode source: 'vibes'"})
    );
}

fn response_body(response: axum::response::Response) -> Vec<u8> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("test runtime");
    runtime
        .block_on(axum::body::to_bytes(response.into_body(), 4096))
        .expect("body bytes")
        .to_vec()
}
