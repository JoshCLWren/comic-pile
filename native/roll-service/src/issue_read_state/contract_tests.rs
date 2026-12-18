//! Contract tests for the handler-registered issue read-state operations (#6757).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("issue read-state OpenAPI")
}

fn statuses(operation: &Value) -> Vec<&str> {
    operation["responses"]
        .as_object()
        .expect("responses")
        .keys()
        .map(String::as_str)
        .collect()
}

fn operation_by_method(document: &Value, path: &str, method: &str) -> Value {
    document["paths"][path][method].clone()
}

#[test]
fn handler_registration_is_the_issue_read_state_contract() {
    let document = document();
    let paths = document["paths"].as_object().expect("paths");

    let expected = [
        (
            "/api/v2/issues/{issue_id}/read-markers",
            "post",
            "issue_read_state_mark_read",
            &["204", "400", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issues/{issue_id}/read-markers",
            "delete",
            "issue_read_state_mark_unread",
            &["204", "400", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issues/{issue_id}/position",
            "put",
            "issue_read_state_move",
            &["204", "401", "404", "409", "422", "503"][..],
        ),
        (
            "/api/v2/issue-read-markers",
            "post",
            "issue_read_state_bulk_mark_read",
            &["200", "400", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issue-read-marker-removals",
            "post",
            "issue_read_state_bulk_mark_unread",
            &["200", "400", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issue-read-operations/{operation_id}",
            "get",
            "issue_read_operation_get",
            &["200", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issue-read-operations/{operation_id}/undo",
            "post",
            "issue_read_operation_undo",
            &["200", "400", "401", "404", "422", "503"][..],
        ),
        (
            "/api/v2/issues/{issue_id}/reader-context",
            "get",
            "issue_read_state_reader_context",
            &["200", "401", "404", "422", "503"][..],
        ),
    ];
    let expected_paths: std::collections::BTreeSet<&str> =
        expected.iter().map(|(path, _, _, _)| *path).collect();
    assert_eq!(
        paths.len(),
        expected_paths.len(),
        "one read-state path entry per unique path"
    );
    let actual_op_count: usize = paths
        .values()
        .map(|item| {
            item.as_object()
                .expect("path item")
                .keys()
                .filter(|key| matches!(key.as_str(), "get" | "post" | "put" | "delete" | "patch"))
                .count()
        })
        .sum();
    assert_eq!(
        actual_op_count,
        expected.len(),
        "one operation per expected method+path"
    );
    let mut count = 0;
    for (path, method, operation_id, codes) in expected {
        let operation = operation_by_method(&document, path, method);
        assert!(operation.is_object(), "missing {method} {path}");
        assert_eq!(
            operation["operationId"],
            json!(operation_id),
            "{method} {path}"
        );
        assert_eq!(statuses(&operation), codes, "{method} {path}");
        assert_eq!(
            operation["security"],
            json!([{"HTTPBearer": []}]),
            "{method} {path} requires a reader"
        );
        count += 1;
    }
    assert_eq!(count, expected.len(), "every expected operation found");
}

#[test]
fn response_bodies_are_the_serialized_dtos() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["IssueBulkRequest"]["properties"]["issue_ids"],
        json!({
            "minItems": 1,
            "maxItems": 100,
            "type": "array",
            "items": { "type": "integer", "format": "int32" }
        })
    );
    assert_eq!(
        schemas["IssueReadOperationResponse"]["required"],
        json!(["id", "operation_type", "created_at", "items"])
    );
    assert_eq!(
        schemas["IssueReadOperationUndoResponse"]["required"],
        json!(["operation", "undone_issue_ids", "skipped_issue_ids"])
    );
    let bulk = &operation_by_method(&document, "/api/v2/issue-read-markers", "post");
    assert_eq!(
        bulk["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        json!("#/components/schemas/IssueBulkRequest")
    );
}
