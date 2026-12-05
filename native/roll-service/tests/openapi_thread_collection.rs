#![allow(clippy::unwrap_used, clippy::expect_used)]
//! #5971 closure-critical verification: the canonical v2 thread collection
//! publishes the documented filtered reads.

use comicpile_roll_service::openapi::canonical_openapi;
use serde_json::Value;

fn document() -> Value {
    serde_json::to_value(canonical_openapi()).expect("canonical OpenAPI document")
}

/// #5971: the standard collection read publishes the documented filtered
/// collections, the `order_by` alias of `sort`, and the stale horizon.
#[test]
fn thread_list_documents_filtered_reads() {
    let doc = document();
    let parameters = doc["paths"]["/api/v2/threads"]["get"]["parameters"]
        .as_array()
        .expect("thread list parameters");
    let names: Vec<&str> = parameters
        .iter()
        .filter_map(|parameter| parameter["name"].as_str())
        .collect();
    for expected in [
        "collection",
        "filter",
        "order_by",
        "days",
        "page_size",
        "page_token",
        "search",
        "sort",
    ] {
        assert!(
            names.contains(&expected),
            "thread list is missing the {expected} parameter: {names:?}"
        );
    }
    assert!(
        doc["paths"]["/api/v2/threads"]["get"]["description"]
            .as_str()
            .is_some_and(|description| description.contains("stale")),
        "the collection read must document the stale collection"
    );
}
