//! Contract tests for the handler-registered auth operations (#6755).

use super::*;
use serde_json::{json, Value};

fn document() -> Value {
    serde_json::to_value(contract_routes().into_openapi()).expect("auth OpenAPI")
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
fn handler_registration_is_the_auth_contract() {
    let document = document();
    let json_body = &["200", "400", "415", "422", "429", "503"][..];
    let expected = [
        ("post", "/api/v2/auth/register", "auth_register", json_body),
        (
            "post",
            "/api/v2/auth/login",
            "auth_login",
            &["200", "400", "401", "415", "422", "429", "503"][..],
        ),
        (
            "post",
            "/api/v2/auth/refresh",
            "auth_refresh",
            &["200", "401", "429", "503"][..],
        ),
        (
            "post",
            "/api/v2/auth/logout",
            "auth_logout",
            &["200", "503"][..],
        ),
        ("get", "/api/v2/auth/csrf", "auth_csrf", &["200"][..]),
        (
            "get",
            "/api/v2/auth/me",
            "auth_me",
            &["200", "401", "503"][..],
        ),
        (
            "post",
            "/api/v2/auth/forgot-password",
            "auth_forgot_password",
            json_body,
        ),
        (
            "post",
            "/api/v2/auth/reset-password",
            "auth_reset_password",
            json_body,
        ),
    ];
    let paths = document["paths"].as_object().expect("paths");
    assert_eq!(paths.len(), 8, "only the eight auth paths are registered");
    for (method, path, operation_id, codes) in expected {
        let operation = &document["paths"][path][method];
        assert_eq!(operation["operationId"], operation_id, "{method} {path}");
        assert_eq!(statuses(operation), codes, "{method} {path}");
        assert_eq!(operation["tags"], json!(["auth"]), "{method} {path}");
    }
}

#[test]
fn only_the_current_user_read_requires_a_bearer_token() {
    let document = document();
    for (path, item) in document["paths"].as_object().expect("paths") {
        for (method, operation) in item.as_object().expect("operations") {
            let secured = operation.get("security").is_some();
            assert_eq!(
                secured,
                path == "/api/v2/auth/me",
                "{method} {path}: login, refresh, logout, CSRF and recovery stay public"
            );
        }
    }
}

#[test]
fn token_and_profile_bodies_are_the_serialized_dtos() {
    let document = document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["TokenResponse"]["required"],
        json!(["access_token", "refresh_token", "token_type"])
    );
    assert_eq!(
        schemas["UserResponse"]["required"],
        json!(["id", "username", "is_admin"]),
        "email stays optional in the schema; the wire value is null when absent"
    );
    assert_eq!(schemas["LogoutResponse"]["required"], json!(["message"]));
    assert_eq!(schemas["CsrfResponse"]["required"], json!(["csrf_token"]));

    let user = serde_json::to_value(UserResponse {
        id: 7,
        username: "reader".into(),
        email: None,
        is_admin: false,
        can_edit_comicvine: false,
    })
    .expect("user");
    assert_eq!(
        user,
        json!({"id": 7, "username": "reader", "email": null, "is_admin": false})
    );
    let logout = serde_json::to_value(LogoutResponse {
        message: "Successfully logged out",
    })
    .expect("logout");
    assert_eq!(logout, json!({"message": "Successfully logged out"}));
}

#[test]
fn refresh_accepts_an_empty_body_and_recovery_takes_a_required_body() {
    let document = document();
    let refresh = &document["paths"]["/api/v2/auth/refresh"]["post"]["requestBody"];
    assert_ne!(
        refresh["required"],
        json!(true),
        "the refresh cookie may stand in"
    );
    for path in [
        "/api/v2/auth/register",
        "/api/v2/auth/login",
        "/api/v2/auth/forgot-password",
        "/api/v2/auth/reset-password",
    ] {
        assert_eq!(
            document["paths"][path]["post"]["requestBody"]["required"],
            json!(true),
            "{path}"
        );
    }
}

#[test]
fn every_json_error_response_documents_the_detail_body() {
    // Auth failures render `{"detail": ...}` (#6957 review); only axum's own
    // body rejections (400 and 415) answer in plain text.
    let document = document();
    for (path, item) in document["paths"].as_object().expect("paths") {
        for (method, operation) in item.as_object().expect("operations") {
            for (status, response) in operation["responses"].as_object().expect("responses") {
                let plain_text = response["description"]
                    .as_str()
                    .is_some_and(|text| text.ends_with("(plain text)"));
                if status.starts_with('2') || plain_text {
                    continue;
                }
                assert!(
                    response["content"]["application/json"]["schema"].is_object(),
                    "{method} {path} {status} documents its JSON error body"
                );
            }
        }
    }
}
