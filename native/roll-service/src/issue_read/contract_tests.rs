//! Contract tests for the handler-registered issue reads (#6757).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("issue read OpenAPI")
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
fn handler_registration_is_the_issue_read_contract() {
    let document = document();
    let expected = [
        (
            "/api/v2/issues/{issue_id}",
            "get_issue",
            &["200", "400", "401", "404", "503"][..],
        ),
        (
            "/api/v2/issues/{issue_id}/dependencies",
            "get_issue_dependencies",
            &["200", "400", "401", "404", "503"][..],
        ),
        (
            "/api/v2/threads/{thread_id}/issueDependencies",
            "get_thread_issue_dependencies",
            &["200", "400", "401", "404", "503"][..],
        ),
        (
            "/api/v2/threads/{thread_id}/issues",
            "list_thread_issues_v2",
            &["200", "400", "401", "404", "422", "503"][..],
        ),
    ];
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.len(), expected.len(), "one read per path");
    for (path, operation_id, codes) in expected {
        let item = paths[path].as_object().expect("path item");
        assert_eq!(
            item.keys().collect::<Vec<_>>(),
            ["get"],
            "{path} is read-only here"
        );
        let operation = &item["get"];
        assert_eq!(operation["operationId"], json!(operation_id), "{path}");
        assert_eq!(statuses(operation), codes, "{path}");
        assert_eq!(
            operation["security"],
            json!([{"HTTPBearer": []}]),
            "{path} requires a reader"
        );
    }
    assert!(
        !paths.contains_key("/api/v1/threads/{thread_id}/issues"),
        "the retired v1 issue list is not published"
    );
}

#[test]
fn response_bodies_are_the_serialized_dtos() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(schemas["IssueStatus"]["enum"], json!(["unread", "read"]));
    assert_eq!(
        schemas["IssueDetailResponse"]["properties"]["status"]["$ref"],
        json!("#/components/schemas/IssueStatus")
    );
    assert_eq!(
        schemas["IssueDetailResponse"]["required"],
        json!([
            "id",
            "thread_id",
            "issue_number",
            "position",
            "status",
            "read_at",
            "created_at",
            "on_sale_date"
        ])
    );
    assert_eq!(
        schemas["ThreadIssueListResponse"]["required"],
        json!(["issues", "total_count", "page_size", "next_page_token"])
    );
    assert_eq!(
        schemas["IssueDependenciesResponse"]["required"],
        json!(["issue_id", "incoming", "outgoing"])
    );
    let list = &document["paths"]["/api/v2/threads/{thread_id}/issues"]["get"];
    let status = list["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .find(|parameter| parameter["name"] == "status")
        .expect("status filter");
    assert_eq!(status["in"], json!("query"));
    assert_eq!(status["required"], json!(false));

    let last_page = serde_json::to_value(ThreadIssueListResponse {
        issues: vec![],
        total_count: 0,
        page_size: 50,
        next_page_token: None,
    })
    .expect("list");
    assert_eq!(last_page["next_page_token"], Value::Null);
}
