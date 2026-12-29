use super::*;
use serde_json::json;

#[test]
fn uncertain_adoption_commit_uses_frozen_recovery_not_confirmed_failure() {
    for state in [None, Some("40003"), Some("08007"), Some("57P01")] {
        let (status, Json(body)) = map_commit_error(adoption_commit_failure(state));
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{state:?}");
        assert_eq!(body["error"]["code"], "database_unavailable");
    }
    let (status, Json(body)) = map_commit_error(adoption_commit_failure(Some("23505")));
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["detail"]["code"], "adoption_unexpected_error");
    assert!(!body.to_string().contains("was not changed"));
}

#[test]
fn cbl_source_reads_are_registered_from_their_handlers() {
    let doc = serde_json::to_value(contract_routes().into_openapi()).expect("contract json");
    let paths = doc["paths"].as_object().expect("paths");
    let mut found: Vec<(&str, &str)> = Vec::new();
    for (path, item) in paths {
        let op = &item["get"];
        assert_eq!(
            op["security"],
            json!([{"HTTPBearer": []}]),
            "{path} security"
        );
        assert!(
            op["responses"]["200"].is_object(),
            "{path} has no 200 response"
        );
        found.push((
            path.as_str(),
            op["operationId"].as_str().expect("operationId"),
        ));
    }
    found.sort();
    assert_eq!(
        found,
        [
            (
                "/api/v1/issue-identity/cbl-sources",
                "discover_cbl_source_lists"
            ),
            (
                "/api/v1/issue-identity/cbl-sources/by-comicvine-issue/{comicvine_issue_id}",
                "find_cbl_sources_by_comicvine_issue",
            ),
            (
                "/api/v1/issue-identity/cbl-sources/{list_id}",
                "get_cbl_source_list"
            ),
        ]
    );
}
