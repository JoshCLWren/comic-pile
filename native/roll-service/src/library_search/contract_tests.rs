//! Contract tests for the handler-registered library reads (#6763).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("library OpenAPI")
}

fn query_names(operation: &Value) -> Vec<&str> {
    operation["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .inspect(|parameter| {
            assert_eq!(parameter["in"], json!("query"));
            assert_eq!(parameter["required"], json!(false));
        })
        .map(|parameter| parameter["name"].as_str().expect("name"))
        .collect()
}

#[test]
fn handler_registration_is_the_library_contract() {
    let document = document();
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.len(), 2, "two library reads");
    for (path, operation_id) in [
        ("/api/v2/library/facets", "facets"),
        ("/api/v2/library/issueMatches", "search"),
    ] {
        let item = paths[path].as_object().expect("path item");
        assert_eq!(
            item.keys().collect::<Vec<_>>(),
            ["get"],
            "{path} is read-only"
        );
        let operation = &item["get"];
        assert_eq!(operation["operationId"], json!(operation_id), "{path}");
        let codes: Vec<&str> = operation["responses"]
            .as_object()
            .expect("responses")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(codes, ["200", "400", "401", "503"], "{path}");
        assert_eq!(operation["security"], json!([{"HTTPBearer": []}]), "{path}");
    }
}

#[test]
fn query_parameters_are_the_deserialized_query_structs() {
    let document = document();
    assert_eq!(
        query_names(&document["paths"]["/api/v2/library/facets"]["get"]),
        ["q", "limit"]
    );
    assert_eq!(
        query_names(&document["paths"]["/api/v2/library/issueMatches"]["get"]),
        [
            "q",
            "scope",
            "tag",
            "character",
            "team",
            "creator",
            "story_arc",
            "limit",
            "page_token"
        ]
    );
    let schemas = &document["components"]["schemas"];
    // Optional values are always serialized, as `null` when absent.
    assert_eq!(
        schemas["FacetsResponse"]["required"],
        json!(["groups", "query"])
    );
    assert_eq!(
        schemas["LibrarySearchResponse"]["required"],
        json!(["items", "next_page_token", "scope"])
    );
}
