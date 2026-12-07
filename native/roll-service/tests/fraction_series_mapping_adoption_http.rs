// #6342: fractional issue labels in series-mapping plans.
// Tests for #6342: issues 1..=99 plus `1/2`; roster has unique regular matches and no half issue.
// Reports 99 safe exact rows plus the unselected half row, and the approved regular rows commit successfully.
#[tokio::test]
async fn queue_bootstrap_regular_issues_plus_half_without_provider_half() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-map-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_only_roster(900_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["unresolved"], json!(1), "{body}");
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 100, "{body}");

    // The half row is unresolved and not default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(half_row["classification"], "unresolved", "{body}");
    assert!(
        !half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve the 99 safe exact rows (all except the half row).
    let approved: Vec<String> = rows
        .iter()
        .filter(|row| row["default_selected"].as_bool().unwrap_or(false))
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 99, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-regular-plus-half-commit",
        approved.clone(),
    ).await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 99, "99 regular rows committed");

    // The half issue must not be confirmed.
    let half_confirmed: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM issue_external_identity_mappings m
                JOIN issues i ON i.id = m.issue_id
                WHERE i.thread_id = $1 AND i.issue_number = '1/2'
                  AND m.status = 'confirmed'
            )",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(!half_confirmed, "half row must not be auto-confirmed");

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}

// #6342: with a unique provider `1/2` issue, the half row is proposed as a
// safe exact match and commits alongside the regular rows.
#[tokio::test]
async fn queue_bootstrap_unique_provider_half_proposes_and_commits() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-half-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_plus_single_half_roster(901_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(100), "{body}");
    let rows = body["rows"].as_array().unwrap();

    // The half row is proposed and default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(half_row["classification"], "safe_exact_match", "{body}");
    assert!(
        half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );
    assert!(
        half_row["proposed_mapping"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve all 100 rows.
    let approved: Vec<String> = rows
        .iter()
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 100, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-unique-half-commit",
        approved.clone(),
    ).await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 100, "all 100 rows committed including half");

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}

// #6342: with two plausible `1/2` candidates, the half row stays unselected
// and reviewable while the regular rows remain selectable and committable.
#[tokio::test]
async fn queue_bootstrap_two_half_candidates_stays_reviewable() {
    let state = test_support::test_state(2)
        .await
        .expect("disposable PostgreSQL required");
    let _guard = test_support::reset_for_test(&state).await;
    let username = format!("frac-dbl-{}-{}", std::process::id(), unique_suffix());
    let (token, csrf, user_id) = register_user(&state, &username).await;
    let thread_id = seed_fraction_thread(&state, user_id).await;
    let issue_ids = fraction_issue_ids(&state, thread_id).await;
    let origin_issue_id = issue_ids[0];
    test_support::install_test_volume_roster(
        FRACTION_VOLUME,
        fraction_volume_fixture(),
        regular_plus_double_half_roster(902_000),
    );

    let body = preview_full(&state, &token, &csrf, FRACTION_VOLUME, origin_issue_id).await;

    assert_eq!(body["scope"]["status"], "available", "{body}");
    assert_eq!(body["counts"]["safe_exact_match"], json!(99), "{body}");
    assert_eq!(body["counts"]["needs_review_ambiguous"], json!(1), "{body}");
    let rows = body["rows"].as_array().unwrap();

    // The half row is ambiguous and not default_selected.
    let half_row = rows
        .iter()
        .find(|row| row["issue_number"] == "1/2")
        .expect("half row present");
    assert_eq!(
        half_row["classification"], "needs_review_ambiguous",
        "{body}"
    );
    assert!(
        !half_row["default_selected"].as_bool().unwrap_or(false),
        "{body}"
    );

    // Approve only the 99 safe exact rows.
    let approved: Vec<String> = rows
        .iter()
        .filter(|row| row["default_selected"].as_bool().unwrap_or(false))
        .map(|row| row["row_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(approved.len(), 99, "{body}");

    commit_preview(
        &state,
        &token,
        &csrf,
        body["preview_token"].as_str().unwrap(),
        "frac-double-half-commit",
        approved.clone(),
    ).await;

    let connection = state.pool.get().await.unwrap();
    let confirmed: i64 = connection
        .query_one(
            "SELECT count(*) FROM issue_external_identity_mappings m
             JOIN issues i ON i.id = m.issue_id
             WHERE i.thread_id = $1 AND m.status = 'confirmed'",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(confirmed, 99, "99 regular rows committed");

    // The half issue must not be confirmed.
    let half_confirmed: bool = connection
        .query_one(
            "SELECT EXISTS (
                SELECT 1 FROM issue_external_identity_mappings m
                JOIN issues i ON i.id = m.issue_id
                WHERE i.thread_id = $1 AND i.issue_number = '1/2'
                  AND m.status = 'confirmed'
            )",
            &[&thread_id],
        )
        .await
        .unwrap()
        .get(0);
    assert!(
        !half_confirmed,
        "ambiguous half row must not be auto-confirmed"
    );

    test_support::clear_test_volume_roster(FRACTION_VOLUME);
}