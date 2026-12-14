//! Contract tests for the handler-registered Roll, dice and reading-boundary
//! operations (#6758). Each operation's OpenAPI entry now comes from the
//! handler that serves it, so these pin the published surface.

use serde_json::{json, Value};

fn operations() -> Vec<(String, String, Value)> {
    let documents = [
        crate::dice_api::contract_routes().into_openapi(),
        crate::roll_offer::contract_routes().into_openapi(),
        crate::roll_reset::contract_routes().into_openapi(),
        crate::roll_switch_prerequisite::contract_routes().into_openapi(),
        crate::roll_tag_filters::contract_routes().into_openapi(),
        crate::roll_resources::contract_routes().into_openapi(),
        crate::reading_boundary::contract_routes().into_openapi(),
    ];
    let mut found = Vec::new();
    for document in documents {
        let document = serde_json::to_value(document).expect("roll OpenAPI");
        for (path, item) in document["paths"].as_object().expect("paths") {
            for (method, operation) in item.as_object().expect("path item") {
                found.push((method.clone(), path.clone(), operation.clone()));
            }
        }
    }
    found.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    found
}

#[test]
fn handler_registration_is_the_roll_contract() {
    let expected = [
        (
            "post",
            "/api/v2/reading-boundaries",
            "reading_boundary_batch",
        ),
        ("post", "/api/v2/roll/dice-command", "manual_die"),
        ("get", "/api/v2/roll/die-state", "die_state"),
        (
            "get",
            "/api/v2/roll/eligible-issue-ids",
            "eligible_issue_ids",
        ),
        ("post", "/api/v2/roll/offer", "offer"),
        ("post", "/api/v2/roll/reset", "reset"),
        (
            "post",
            "/api/v2/roll/switch-prerequisite",
            "switch_prerequisite",
        ),
        ("get", "/api/v2/roll/tagFilters", "get_tag_filters"),
        ("put", "/api/v2/roll/tagFilters", "put_tag_filters"),
        ("post", "/api/v2/roll/unsnooze", "unsnooze"),
    ];
    let operations = operations();
    let actual: Vec<(&str, &str, &str)> = operations
        .iter()
        .map(|(method, path, operation)| {
            (
                method.as_str(),
                path.as_str(),
                operation["operationId"].as_str().expect("operationId"),
            )
        })
        .collect();
    assert_eq!(actual, expected, "exactly the Roll operations, each once");
    for (method, path, operation) in &operations {
        assert_eq!(
            operation["security"],
            json!([{"HTTPBearer": []}]),
            "{method} {path} requires a reader"
        );
        let responses = operation["responses"].as_object().expect("responses");
        assert!(
            responses.contains_key("200"),
            "{method} {path} documents success"
        );
        assert!(
            responses.contains_key("401"),
            "{method} {path} documents sign-in"
        );
        assert!(
            responses.contains_key("503"),
            "{method} {path} documents an unavailable database"
        );
        if method != "get" {
            assert!(
                responses.contains_key("415"),
                "{method} {path} documents a non-JSON body"
            );
            assert!(
                responses.contains_key("422"),
                "{method} {path} documents an invalid body"
            );
        }
    }
}

#[test]
fn canonical_document_publishes_each_roll_path_from_its_handler() {
    let canonical = serde_json::to_value(crate::openapi::canonical_openapi()).expect("canonical");
    for (method, path, operation) in operations() {
        assert_eq!(
            canonical["paths"][&path][&method], operation,
            "{method} {path} in the canonical contract is the handler's own entry"
        );
    }
}
