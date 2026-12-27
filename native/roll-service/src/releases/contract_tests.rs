//! Contract tests for the handler-registered public releases reads (#6765, #7623).

use super::*;
use serde_json::{json, Value};

#[test]
fn handler_registration_publishes_only_the_live_releases_read() {
    let document: Value =
        serde_json::to_value(contract_routes().into_openapi()).expect("releases OpenAPI");
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(
        paths.keys().map(String::as_str).collect::<Vec<_>>(),
        ["/api/v2/releases", "/api/v2/releases/sourceIdentities"]
    );
    let identities = paths["/api/v2/releases/sourceIdentities"]
        .as_object()
        .expect("source identities path item");
    assert_eq!(
        identities.keys().collect::<Vec<_>>(),
        ["get"],
        "read-only"
    );
    let identities_operation = &identities["get"];
    assert_eq!(
        identities_operation["operationId"],
        json!("releases_recorded_sources")
    );
    assert!(
        identities_operation.get("security").is_none(),
        "recorded source identities are public"
    );
    let identity_names: Vec<&str> = identities_operation["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .map(|parameter| parameter["name"].as_str().expect("name"))
        .collect();
    assert_eq!(identity_names, ["repository", "since"]);
    let item = paths["/api/v2/releases"].as_object().expect("path item");
    assert_eq!(item.keys().collect::<Vec<_>>(), ["get"], "read-only");
    let operation = &item["get"];
    assert_eq!(operation["operationId"], json!("releases_list"));
    let codes: Vec<&str> = operation["responses"]
        .as_object()
        .expect("responses")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(codes, ["200", "400", "422", "503"]);
    assert!(
        operation.get("security").is_none(),
        "release notes are public"
    );
    let names: Vec<&str> = operation["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .map(|parameter| parameter["name"].as_str().expect("name"))
        .collect();
    assert_eq!(names, ["limit", "cursor"]);
    assert_eq!(
        operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
        json!("#/components/schemas/ReleaseListResponse")
    );
}

#[test]
fn retired_v1_release_writer_operations_stay_unpublished() {
    let document = serde_json::to_value(crate::openapi::canonical_openapi()).expect("OpenAPI");
    let paths = document["paths"].as_object().expect("paths");
    for path in [
        "/api/v1/releases/",
        "/api/v1/releases/source",
        "/api/v1/releases/{release_id}",
        "/api/v1/releases/{release_id}/retract",
    ] {
        assert!(!paths.contains_key(path), "{path} is retired (#5958)");
    }
}
