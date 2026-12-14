//! Contract tests for the handler-registered reader-stats read (#6763).

use super::*;
use serde_json::{json, Value};

#[test]
fn handler_registration_is_the_reader_stats_contract() {
    let document: Value =
        serde_json::to_value(contract_routes().into_openapi()).expect("reader stats OpenAPI");
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.keys().collect::<Vec<_>>(), ["/api/v2/readerStats"]);
    let item = paths["/api/v2/readerStats"].as_object().expect("path item");
    assert_eq!(item.keys().collect::<Vec<_>>(), ["get"], "read-only");
    let operation = &item["get"];
    assert_eq!(operation["operationId"], json!("reader_stats"));
    let codes: Vec<&str> = operation["responses"]
        .as_object()
        .expect("responses")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(codes, ["200", "400", "401", "503"]);
    assert_eq!(operation["security"], json!([{"HTTPBearer": []}]));
    let names: Vec<&str> = operation["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .inspect(|parameter| {
            assert_eq!(parameter["in"], json!("query"));
            assert_eq!(parameter["required"], json!(false));
        })
        .map(|parameter| parameter["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, ["from", "to", "days", "timezone"]);
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        json!("#/components/schemas/ReaderStatsResponse")
    );
    // The common 503 is the database_unavailable envelope, not ErrorBody;
    // pin that no JSON body is documented for it (the rarer request-timeout
    // path is the only ErrorBody 503 the handler can return).
    assert!(
        operation["responses"]["503"].get("content").is_none(),
        "503 must not document an ErrorBody body: {operation}",
    );
    for code in ["400", "401"] {
        assert_eq!(
            operation["responses"][code]["content"]["application/json"]["schema"]["$ref"],
            json!("#/components/schemas/ErrorBody"),
            "{code} keeps the documented JSON envelope",
        );
    }
}
