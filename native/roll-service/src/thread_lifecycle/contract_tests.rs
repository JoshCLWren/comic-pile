//! Contract tests for the handler-registered Thread and membership operations
//! (#6756).

use super::contract_routes;
use serde_json::Value;

/// Path, method and operationId for each served operation in
/// `thread_lifecycle::contract_routes`.
const OPERATIONS: [(&str, &str, &str); 4] = [
    ("/api/v2/threads", "post", "create_thread_v2"),
    ("/api/v2/threads/{thread_id}", "patch", "patch_thread"),
    (
        "/api/v2/threads:checkDuplicates",
        "post",
        "check_duplicates",
    ),
    (
        "/api/v2/reading-order-groups:resolveMemberships",
        "post",
        "dependency_groups_v2_resolve_memberships",
    ),
];

#[test]
fn contract_routes_publishes_only_the_served_operations() {
    let document: Value =
        serde_json::to_value(contract_routes().into_openapi()).expect("thread lifecycle contract");
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(
        paths.len(),
        OPERATIONS.len(),
        "one entry per served operation"
    );
    for (path, method, operation_id) in OPERATIONS {
        assert_eq!(
            document["paths"][path][method]["operationId"], operation_id,
            "{method} {path}"
        );
    }
}

/// The membership batch action moved out of the documentation-only
/// `DependencyGroupsV2Api`; its response is the bounded thread-id map and both
/// request/response types stay in the published contract.
#[test]
fn resolve_memberships_contract_is_derived_from_the_handler() {
    let document: Value =
        serde_json::to_value(contract_routes().into_openapi()).expect("thread lifecycle contract");
    let operation = &document["paths"]["/api/v2/reading-order-groups:resolveMemberships"]["post"];
    assert_eq!(
        operation["operationId"],
        "dependency_groups_v2_resolve_memberships"
    );
    // The committed snapshot carries this exact summary and description.
    // Handler doc comments feed utoipa's extraction, so this guards the
    // doc-comment shape from drifting before an allowed lane can regenerate.
    assert_eq!(
        operation["summary"],
        "Documentation-only operation for the bounded v2 membership batch action."
    );
    assert_eq!(
        operation["description"],
        "Resolve group memberships for several owned threads in one bounded response (AIP-136)."
    );
    assert_eq!(
        operation["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/GroupsBatchRequest"
    );
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"],
        serde_json::json!({
            "additionalProperties": {
                "items": {"$ref": "#/components/schemas/DependencyGroupSummary"},
                "type": "array"
            },
            "propertyNames": {"type": "string"},
            "type": "object"
        })
    );
    assert_eq!(operation["tags"][0], "reading-order-groups");
    assert_eq!(
        operation["security"][0]["HTTPBearer"],
        serde_json::json!([])
    );
}

/// No second registration shape for the membership batch action: the family
/// mount merges the contract router and declares no literal `.route(...)` for
/// it (a duplicate mount would shadow or drift from the contract).
#[test]
fn family_mount_has_no_duplicate_resolve_memberships_route() {
    let mount = include_str!("../routes/thread_lifecycle.rs");
    let mut rest = mount;
    let mut literal_routes = Vec::new();
    while let Some(start) = rest.find(".route(") {
        let after = rest[start + ".route(".len()..].trim_start();
        if let Some(literal) = after.strip_prefix('"') {
            if let Some(end) = literal.find('"') {
                literal_routes.push(&literal[..end]);
            }
        }
        rest = &rest[start + ".route(".len()..];
    }
    assert!(
        !literal_routes.contains(&"/api/v2/reading-order-groups:resolveMemberships"),
        "thread_lifecycle family must not literal-mount the membership batch action: {literal_routes:?}"
    );
    assert!(mount.contains("thread_lifecycle::contract_routes()"));
}
