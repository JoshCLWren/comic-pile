//! Contract tests for the handler-registered dependency operations (#6762).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("dependencies OpenAPI")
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
fn handler_registration_is_the_dependencies_contract() {
    let document = document();
    let expected = [
        (
            "post",
            "/api/v2/dependencies/",
            "create_dependency",
            &["201", "400", "401", "404", "409", "415", "422", "503"][..],
        ),
        (
            "get",
            "/api/v2/dependencies/blocked",
            "list_blocked_legacy_dependencies",
            &["200", "401", "503"][..],
        ),
        (
            "delete",
            "/api/v2/dependencies/{dependency_id}",
            "delete_dependency",
            &["200", "400", "401", "404", "503"][..],
        ),
        (
            "get",
            "/api/v2/dependencies/{dependency_id}",
            "get_legacy_dependency",
            &["200", "400", "401", "404", "503"][..],
        ),
        (
            "patch",
            "/api/v2/dependencies/{dependency_id}",
            "update_legacy_dependency",
            &["200", "400", "401", "404", "409", "415", "422", "503"][..],
        ),
        (
            "get",
            "/api/v2/threads/{thread_id}/dependencies",
            "get_thread_dependencies",
            &["200", "400", "401", "404", "503"][..],
        ),
    ];
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.len(), 4, "four dependency paths are registered");
    let operations: usize = paths
        .values()
        .map(|item| item.as_object().expect("path item").len())
        .sum();
    assert_eq!(operations, expected.len(), "no extra operations");
    for (method, path, operation_id, codes) in expected {
        let operation = &document["paths"][path][method];
        assert_eq!(
            operation["operationId"],
            json!(operation_id),
            "{method} {path}"
        );
        assert_eq!(statuses(operation), codes, "{method} {path}");
        assert_eq!(
            operation["security"],
            json!([{"HTTPBearer": []}]),
            "{method} {path} requires a reader"
        );
    }
}

#[test]
fn request_and_response_bodies_are_the_serialized_dtos() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["DependencyCreateRequest"]["required"],
        json!(["source_type", "source_id", "target_type", "target_id"])
    );
    assert_eq!(
        schemas["DependencyDeletedResponse"]["required"],
        json!(["message"])
    );
    assert_eq!(
        schemas["ThreadDependenciesResponse"]["required"],
        json!(["blocking", "blocked_by"])
    );
    let create = &document["paths"]["/api/v2/dependencies/"]["post"];
    assert_eq!(create["requestBody"]["required"], json!(true));
    assert_eq!(
        create["responses"]["201"]["content"]["application/json"]["schema"]["$ref"],
        json!("#/components/schemas/DependencyResponse")
    );
    let blocked = &document["paths"]["/api/v2/dependencies/blocked"]["get"];
    assert_eq!(
        blocked["responses"]["200"]["content"]["application/json"]["schema"]["items"]["type"],
        json!("integer")
    );

    let deleted = serde_json::to_value(DependencyDeletedResponse {
        message: "Dependency deleted",
    })
    .expect("deleted");
    assert_eq!(deleted, json!({"message": "Dependency deleted"}));
}
