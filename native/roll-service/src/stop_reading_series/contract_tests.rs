//! Contract tests for the handler-registered stop/resume reading-series
//! operations (#6756, #7323).

use super::contract_routes;
use serde_json::Value;

/// Path, operationId and pinned snapshot summary for each served operation.
const OPERATIONS: [(&str, &str, &str); 2] = [
    (
        "/api/v2/queue-exclusions:stopReadingSeries",
        "stop_reading_series",
        "Documentation-only operation for the stop-reading-series custom method.",
    ),
    (
        "/api/v2/queue-exclusions:resumeReadingSeries",
        "resume_reading_series",
        "Documentation-only operation for the resume-reading-series custom method.",
    ),
];

#[test]
fn stop_resume_operations_are_in_canonical_contract() {
    let document: Value =
        serde_json::to_value(crate::openapi::canonical_openapi()).expect("canonical OpenAPI");
    for (path, operation_id, _) in OPERATIONS {
        assert_eq!(
            document["paths"][path]["post"]["operationId"], operation_id,
            "{path}"
        );
    }
    for schema in [
        "StopReadingSeriesRequest",
        "StopReadingSeriesResponse",
        "ResumeReadingSeriesRequest",
        "ResumeReadingSeriesResponse",
    ] {
        assert!(
            document["components"]["schemas"].get(schema).is_some(),
            "{schema}"
        );
    }
}

/// The contract ownership is the handler itself: `routes!` only compiles
/// for a handler carrying `#[utoipa::path]`, so this document is exactly
/// the two served operations and nothing documentation-only.
#[test]
fn contract_routes_publishes_the_served_operations() {
    let document: Value =
        serde_json::to_value(contract_routes().into_openapi()).expect("stop/resume OpenAPI");
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.len(), 2, "only the two served custom methods");
    for (path, operation_id, summary) in OPERATIONS {
        let operation = &document["paths"][path]["post"];
        assert_eq!(operation["operationId"], operation_id, "{path}");
        // The committed snapshot has this exact summary and no description.
        // Handler doc comments feed utoipa's summary/description extraction,
        // so this guards the doc-comment shape from adding a description.
        assert_eq!(operation["summary"], summary, "{path}");
        assert!(
            operation.get("description").is_none(),
            "{path} must not generate an OpenAPI description"
        );
    }
    assert!(document["components"]["schemas"]["StopReadingSeriesRequest"].is_object());
    assert!(document["components"]["schemas"]["ResumeReadingSeriesResponse"].is_object());
}

/// No second registration shape for these operations: the family mount
/// merges the contract router and declares no literal `.route(...)` of
/// its own (a duplicate mount would shadow or drift from the contract).
#[test]
fn family_mount_has_no_duplicate_registration() {
    let mount = include_str!("../routes/queue_exclusions.rs");
    assert!(
        !mount.contains(".route("),
        "queue_exclusions family must mount only contract routers"
    );
    assert!(mount.contains("stop_reading_series::contract_routes()"));
}
