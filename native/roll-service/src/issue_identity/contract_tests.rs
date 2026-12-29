use super::*;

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

