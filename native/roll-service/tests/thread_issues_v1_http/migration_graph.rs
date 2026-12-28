use super::*;

#[tokio::test]
async fn conversion_of_existing_issues_cannot_restore_a_cycle_through_an_exclusion() {
    let (state, token, csrf, _user, _guard) = setup_user("mig-graph-ret").await;
    let (status, _) = send(
        &state,
        post(
            "/api/v1/threads/1:migrateToIssuesSimple",
            &token,
            &csrf,
            Some(json!({"issue_number": "2"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
