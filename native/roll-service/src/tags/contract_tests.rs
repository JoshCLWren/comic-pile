//! Contract tests for the handler-registered tag operations (#6764).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("tags OpenAPI")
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
fn handler_registration_is_the_tags_contract() {
    let document = document();
    let reads = &["200", "400", "401", "404", "503"][..];
    let writes = &[
        "200", "400", "401", "403", "404", "409", "415", "422", "503",
    ][..];
    let expected = [
        (
            "get",
            "/api/v2/tags",
            "list_tags",
            &["200", "401", "503"][..],
        ),
        (
            "post",
            "/api/v2/tags",
            "create_tag",
            &["200", "400", "401", "403", "409", "415", "422", "503"][..],
        ),
        (
            "get",
            "/api/v2/tags/effective/issues/{issue_id}",
            "effective_tags_for_issue",
            reads,
        ),
        (
            "get",
            "/api/v2/tags/effective/plans/{plan_id}",
            "effective_tags_for_plan",
            reads,
        ),
        (
            "get",
            "/api/v2/tags/effective/threads/{thread_id}",
            "effective_tags_for_thread",
            reads,
        ),
        (
            "get",
            "/api/v2/tags/effective/threads/{thread_id}/issues",
            "effective_tags_for_thread_issues",
            reads,
        ),
        ("get", "/api/v2/tags/{tag_id}", "get_tag", reads),
        ("patch", "/api/v2/tags/{tag_id}", "update_tag", writes),
        (
            "delete",
            "/api/v2/tags/{tag_id}",
            "delete_tag",
            &["200", "400", "401", "403", "404", "503"][..],
        ),
        ("get", "/api/v2/tags/{tag_id}/usage", "get_tag_usage", reads),
        (
            "post",
            "/api/v2/tags/{tag_id}/assignments",
            "assign_tag",
            writes,
        ),
        (
            "delete",
            "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
            "unassign_tag",
            &["200", "400", "401", "403", "404", "503"][..],
        ),
        (
            "post",
            "/api/v2/tags/{tag_id}/assignment-batches",
            "bulk_assign_tag",
            writes,
        ),
        (
            "post",
            "/api/v2/tags/{tag_id}/unassignment-batches",
            "bulk_unassign_tag",
            &["200", "400", "401", "403", "404", "415", "422", "503"][..],
        ),
    ];

    let mut registered: Vec<(String, String)> = document["paths"]
        .as_object()
        .expect("paths")
        .iter()
        .flat_map(|(path, item)| {
            item.as_object()
                .expect("path item")
                .keys()
                .map(move |method| (method.clone(), path.clone()))
        })
        .collect();
    registered.sort();
    let mut wanted: Vec<(String, String)> = expected
        .iter()
        .map(|(method, path, _, _)| (method.to_string(), path.to_string()))
        .collect();
    wanted.sort();
    assert_eq!(registered, wanted);

    for (method, path, operation_id, codes) in expected {
        let operation = &document["paths"][path][method];
        assert_eq!(operation["operationId"], operation_id, "{method} {path}");
        assert_eq!(operation["tags"], json!(["tags"]), "{method} {path}");
        assert_eq!(
            operation["security"],
            json!([{"HTTPBearer": []}]),
            "{method} {path}"
        );
        assert_eq!(statuses(operation), codes, "{method} {path}");
        assert!(
            operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"]
                .is_string(),
            "{method} {path} 200 body"
        );
        for code in ["401", "403", "404", "409"] {
            if let Some(response) = operation["responses"].get(code) {
                assert_eq!(
                    response["content"]["application/json"]["schema"]["$ref"],
                    "#/components/schemas/ErrorBody",
                    "{method} {path} {code}"
                );
            }
        }
    }
}

#[test]
fn closed_vocabularies_publish_as_enums() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(schemas["TagScope"]["enum"], json!(["global", "private"]));
    assert_eq!(
        schemas["TagTargetType"]["enum"],
        json!(["Issue", "Thread", "ContinuityPlan"])
    );
    for (schema, field) in [
        ("Tag", "scope"),
        ("NearMatch", "scope"),
        ("CreateTagRequest", "scope"),
    ] {
        assert_eq!(
            schemas[schema]["properties"][field]["$ref"], "#/components/schemas/TagScope",
            "{schema}.{field}"
        );
    }
    for schema in ["AssignTagRequest", "BulkAssignRequest"] {
        assert_eq!(
            schemas[schema]["properties"]["target_type"]["$ref"],
            "#/components/schemas/TagTargetType",
            "{schema}.target_type"
        );
    }
    let unassign = &document["paths"]
        ["/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}"]["delete"]["parameters"];
    assert!(unassign.to_string().contains("TagTargetType"), "{unassign}");
    let list = &document["paths"]["/api/v2/tags"]["get"]["parameters"];
    assert_eq!(list[0]["name"], "search");
    assert_eq!(list[0]["in"], "query");
}

#[test]
fn request_defaults_and_always_written_fields_match_serde() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    let required = |name: &str| -> Vec<String> {
        serde_json::from_value(schemas[name]["required"].clone()).unwrap_or_default()
    };
    assert_eq!(required("CreateTagRequest"), ["name"]);
    assert!(required("UpdateTagRequest").is_empty());
    assert!(required("Tag").contains(&"owner_user_id".to_string()));

    let request: CreateTagRequest = serde_json::from_value(json!({"name": "Noir"})).unwrap();
    assert_eq!(
        (
            request.color.as_str(),
            request.scope.as_str(),
            request.include_near_matches
        ),
        ("red", "private", true)
    );
    let tag = serde_json::to_value(Tag {
        id: 1,
        name: "Noir".into(),
        normalized_name: "noir".into(),
        scope: "global".into(),
        owner_user_id: None,
        color: "red".into(),
        created_at: "2026-12-14T00:00:00Z".into(),
        updated_at: "2026-12-14T00:00:00Z".into(),
    })
    .unwrap();
    assert_eq!(tag["owner_user_id"], Value::Null);
}

#[test]
fn write_400s_document_json_business_and_plain_text_extractor_bodies() {
    let document = document();
    for (method, path) in [
        ("post", "/api/v2/tags"),
        ("patch", "/api/v2/tags/{tag_id}"),
        ("post", "/api/v2/tags/{tag_id}/assignments"),
        (
            "delete",
            "/api/v2/tags/{tag_id}/assignments/{target_type}/{target_id}",
        ),
        ("post", "/api/v2/tags/{tag_id}/assignment-batches"),
        ("post", "/api/v2/tags/{tag_id}/unassignment-batches"),
    ] {
        let response = &document["paths"][path][method]["responses"]["400"];
        let content = response["content"]
            .as_object()
            .unwrap_or_else(|| panic!("{method} {path} 400 content"));
        let mut media_types: Vec<&str> = content.keys().map(String::as_str).collect();
        media_types.sort();
        assert_eq!(
            media_types,
            ["application/json", "text/plain"],
            "{method} {path} 400 media types"
        );
        assert_eq!(
            content["application/json"]["schema"]["$ref"], "#/components/schemas/ErrorBody",
            "{method} {path} 400 json body"
        );
        assert_eq!(
            content["text/plain"]["schema"]["type"], "string",
            "{method} {path} 400 plain-text body"
        );
    }
}

#[tokio::test]
async fn unsupported_target_type_is_rejected_with_the_documented_400() {
    use axum::response::IntoResponse;
    for target_type in ["Issue", "Thread", "ContinuityPlan"] {
        assert!(
            validate_supported_target_type(target_type).is_ok(),
            "{target_type}"
        );
    }
    for target_type in ["Bogus", "issue", ""] {
        let error = validate_supported_target_type(target_type)
            .expect_err("unsupported target type")
            .into_response();
        assert_eq!(error.status().as_u16(), 400, "{target_type}");
        let bytes = axum::body::to_bytes(error.into_body(), 4096).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            body["detail"],
            format!(
                "Unsupported target type '{target_type}'. Supported types: Issue, Thread, ContinuityPlan"
            ),
            "{target_type}"
        );
    }
}

#[tokio::test]
async fn business_rejections_serialize_as_the_documented_error_body() {
    use axum::response::IntoResponse;
    for (error, status) in [
        (not_found("Tag 9 does not exist"), 404),
        (forbidden("Only administrators can create global tags"), 403),
        (conflict("A tag with this name already exists"), 409),
        (bad_request("Tag name cannot be empty"), 400),
    ] {
        let response = error.into_response();
        assert_eq!(response.status().as_u16(), status);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(body["detail"].is_string(), "{status}: {body}");
        assert_eq!(body.as_object().unwrap().len(), 1, "{status}: {body}");
    }
}
