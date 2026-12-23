//! Contract tests for the handler-registered queue and queue-exclusion
//! operations (#6756).

use serde_json::Value;

/// Restoring or resuming a series enters at the front of the queue (#7726).
#[test]
fn restored_series_enter_at_the_front_of_the_queue() {
    assert_eq!(super::RESTORE_QUEUE_POSITION, 1);
}

fn statuses(operation: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = operation["responses"]
        .as_object()
        .expect("responses")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// Every response the handler answers through `ApiError` names the JSON
/// error body; only extractor rejections are documented as plain text.
fn assert_error_bodies(operation: &Value, label: &str) {
    for (status, response) in operation["responses"].as_object().expect("responses") {
        if status.starts_with('2') {
            continue;
        }
        let description = response["description"].as_str().unwrap_or_default();
        let documented = response["content"]["application/json"]["schema"].is_object();
        if description.ends_with("(plain text)") {
            assert!(
                !documented,
                "{label} {status} is plain text but documents JSON"
            );
        } else {
            assert!(documented, "{label} {status} omits its JSON error body");
        }
    }
}

fn check(document: &Value, expected: &[(&str, &str, &str, &[&str])]) {
    let paths = document["paths"].as_object().expect("paths");
    let mut seen = 0;
    for (method, path, operation_id, codes) in expected {
        let operation = &document["paths"][path][method];
        assert_eq!(operation["operationId"], *operation_id, "{method} {path}");
        assert_eq!(statuses(operation), *codes, "{method} {path}");
        assert_eq!(
            operation["security"][0]["HTTPBearer"],
            serde_json::json!([]),
            "{method} {path}"
        );
        assert_error_bodies(operation, &format!("{method} {path}"));
        seen += 1;
    }
    let documented: usize = paths
        .values()
        .map(|item| item.as_object().map_or(0, |methods| methods.len()))
        .sum();
    assert_eq!(documented, seen, "no undeclared operation is registered");
}

#[test]
fn queue_handlers_are_the_queue_contract() {
    let document =
        serde_json::to_value(crate::queue::contract_routes().into_openapi()).expect("queue");
    check(
        &document,
        &[
            (
                "get",
                "/api/v2/queue-entries/{thread_id}",
                "get_queue_entry",
                &["200", "400", "401", "404", "503"],
            ),
            (
                "patch",
                "/api/v2/queue-entries/{thread_id}",
                "update_queue_entry",
                &["200", "400", "401", "404", "415", "422", "503"],
            ),
            (
                "post",
                "/api/v2/queue-orders",
                "create_queue_order",
                &["200", "201", "400", "401", "415", "422", "503"],
            ),
        ],
    );
}

#[test]
fn exclusion_handlers_are_the_queue_exclusion_contract() {
    let document =
        serde_json::to_value(super::contract_routes().into_openapi()).expect("queue exclusions");
    check(
        &document,
        &[
            (
                "post",
                "/api/v2/queue-exclusions",
                "bulk_exclude",
                &["200", "400", "401", "404", "415", "422", "503"],
            ),
            (
                "post",
                "/api/v2/queue-exclusions/restore",
                "bulk_restore",
                &["200", "400", "401", "415", "422", "503"],
            ),
            (
                "post",
                "/api/v2/queue-exclusions/status:check",
                "check_excluded_status",
                &["200", "400", "401", "415", "422", "503"],
            ),
            (
                "post",
                "/api/v2/queue-exclusion-groups/{group_id}/restore",
                "restore_group",
                &["200", "400", "401", "503"],
            ),
        ],
    );
    for (path, schema) in [
        ("/api/v2/queue-exclusions", "BulkQueueExclusionRequest"),
        (
            "/api/v2/queue-exclusions/restore",
            "BulkQueueRestoreRequest",
        ),
        (
            "/api/v2/queue-exclusions/status:check",
            "ExcludedStatusCheckRequest",
        ),
    ] {
        assert_eq!(
            document["paths"][path]["post"]["requestBody"]["content"]["application/json"]["schema"]
                ["$ref"],
            format!("#/components/schemas/{schema}"),
            "{path}"
        );
    }
    assert!(document["components"]["schemas"]["ExcludedStatusCheckResponse"].is_object());
}
