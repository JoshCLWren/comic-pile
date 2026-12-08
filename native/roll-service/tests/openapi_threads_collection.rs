#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5971: the canonical v2 contract publishes the documented thread-list
//! filtered reads. This lives outside `openapi.rs` so the contract module stays
//! within its file-size cap; `canonical_openapi` is the same public entrypoint.

/// The generated threads/runtime/same-path contracts expose `collection`, the
/// `order_by` alias of `sort`, and the `days` stale horizon.
#[test]
fn thread_collection_read_publishes_filtered_read_parameters() {
    let doc = serde_json::to_value(comicpile_roll_service::openapi::canonical_openapi())
        .expect("canonical OpenAPI document");
    let parameters = doc["paths"]["/api/v2/threads"]["get"]["parameters"]
        .as_array()
        .expect("GET /api/v2/threads parameters");
    for (name, description_fragment) in [
        ("collection", "completed"),
        ("order_by", "Alias of sort"),
        ("days", "1-3650"),
    ] {
        let parameter = parameters
            .iter()
            .find(|candidate| candidate["name"] == name && candidate["in"] == "query")
            .unwrap_or_else(|| panic!("missing {name} query parameter"));
        let description = parameter["description"].as_str().unwrap_or_default();
        assert!(
            description.contains(description_fragment),
            "{name} must document {description_fragment}: {parameter:?}"
        );
    }
}
