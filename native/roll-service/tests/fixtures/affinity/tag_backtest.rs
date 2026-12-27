//! #7171: tag-driven history through the real affinity router (DB-backed).

use super::*;

async fn make_tag(conn: &Conn, name: &str) -> i32 {
    conn.query_one(
        "INSERT INTO tags(name, normalized_name, scope, color, created_at, updated_at) \
         VALUES ($1::text, lower($1::text), 'global', '#225588', NOW(), NOW()) RETURNING id",
        &[&name],
    )
    .await
    .unwrap()
    .get(0)
}

async fn assign_tag(conn: &Conn, tag_id: i32, issue_id: i32) {
    conn.execute(
        "INSERT INTO tag_assignments_arc(tag_id, created_at, issue_id, thread_id, custom_cbl_list_id) \
         VALUES ($1, NOW(), $2, NULL, NULL)",
        &[&tag_id, &issue_id],
    )
    .await
    .unwrap();
}

/// #7171: a tag-driven reader reaches a completed paired backtest and the
/// target prediction is served by the tag family, not forced through
/// creator evidence it does not have.
#[tokio::test]
async fn tag_driven_history_completes_backtest_and_predicts_from_tags() {
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-tag-backtest").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Series Tag Backtest").await;
    let moody = make_tag(&conn, "moody").await;
    for index in 0..20i64 {
        let id = issue(
            &conn,
            thread_id,
            &format!("{index}"),
            index as i32,
            if index % 3 == 0 { "unread" } else { "read" },
        )
        .await;
        credit_identity(
            &conn,
            id,
            &format!("cv-tagbt-{user_id}-{index}-{}", unique_suffix()),
            json!([credit(100, "Writer One", "writer")]),
        )
        .await;
        rate(
            &conn,
            user_id,
            thread_id,
            id,
            if index % 2 == 0 { 5.0 } else { 1.0 },
        )
        .await;
        if index % 2 == 0 {
            assign_tag(&conn, moody, id).await;
        }
    }
    // Spread rate timestamps so the chronological split has three folds.
    conn.execute(
        "UPDATE events SET timestamp = timestamp + (issue_id % 20) * interval '1 hour' \
         WHERE user_id = $1 AND type = 'rate'",
        &[&user_id],
    )
    .await
    .unwrap();
    let target = issue(&conn, thread_id, "99", 99, "unread").await;
    assign_tag(&conn, moody, target).await;
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["backtest"]["status"], "completed", "{body:?}");
    assert!(body["backtest"]["validation_mae"].is_number(), "{body:?}");
    assert!(body["backtest"]["validation_rmse"].is_number(), "{body:?}");
    assert!(body["backtest"]["test_mae"].is_number(), "{body:?}");
    assert!(
        body["backtest"]["validation_coverage"].as_f64().unwrap() > 0.0,
        "{body:?}"
    );
    assert_eq!(body["status"], "ready", "{body:?}");
    // The tag is the only target feature and it is positively associated.
    assert!(
        body["estimate"].as_f64().unwrap() > body["personal_mean"].as_f64().unwrap(),
        "{body:?}"
    );
    assert!(
        body["contributions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["namespace"] == "custom"),
        "{body:?}"
    );
    assert!(
        !body["model"].as_str().unwrap().starts_with("creator"),
        "{body:?}"
    );
    // Verify the new per-family DTO fields are present and correctly structured
    // (#7171: paired family comparison metrics)
    let backtest = &body["backtest"];

    // retrospective: FamilyComparisonDto with timing "retrospective"
    let retrospective = &backtest["retrospective"];
    assert!(
        retrospective.is_object(),
        "retrospective should be object: {body:?}"
    );
    assert_eq!(
        retrospective["timing"].as_str().unwrap(),
        "retrospective",
        "retrospective timing: {body:?}"
    );
    assert_eq!(
        retrospective["status"].as_str().unwrap(),
        "completed",
        "retrospective status: {body:?}"
    );
    assert!(
        !retrospective["families"].as_array().unwrap().is_empty(),
        "retrospective families non-empty: {body:?}"
    );
    let retro_family = &retrospective["families"][0];
    assert!(
        retro_family["validation_rows"].as_i64().unwrap() > 0,
        "retrospective family validation_rows: {body:?}"
    );
    // Validate strata content: dimension, value, rows, MAE/RMSE/coverage
    let strata = retro_family["strata"]
        .as_array()
        .expect("strata should be array");
    assert!(
        !strata.is_empty(),
        "retrospective family should have strata: {body:?}"
    );
    for stratum in strata {
        assert!(
            !stratum["dimension"].as_str().unwrap().is_empty(),
            "stratum dimension should be non-empty: {body:?}"
        );
        assert!(
            !stratum["value"].as_str().unwrap().is_empty(),
            "stratum value should be non-empty: {body:?}"
        );
        // A stratum is emitted when at least one of validation_rows or test_rows is positive
        // (push_stratum skips only when both are zero)
        let validation_rows = stratum["validation_rows"].as_i64().unwrap();
        let test_rows = stratum["test_rows"].as_i64().unwrap();
        assert!(
            validation_rows >= 0 && test_rows >= 0 && (validation_rows > 0 || test_rows > 0),
            "stratum must have nonnegative rows and at least one positive: {body:?}"
        );
        let coverage = stratum["test_coverage"].as_f64().unwrap();
        assert!(
            (0.0..=1.0).contains(&coverage),
            "stratum test_coverage: {body:?}"
        );
        // MAE/RMSE may be null when stratum has no test rows
        if let Some(mae) = stratum["test_mae"].as_f64() {
            assert!(mae >= 0.0, "stratum test_mae: {body:?}");
        }
    }

    // as_of_rating: FamilyComparisonDto with timing describing tag filtering
    let as_of = &backtest["as_of_rating"];
    assert!(as_of.is_object(), "as_of_rating should be object: {body:?}");
    assert_eq!(
        as_of["timing"].as_str().unwrap(),
        "as_of_rating_tags_provider_metadata_retrospective",
        "as_of_rating timing: {body:?}"
    );
    assert_eq!(
        as_of["status"].as_str().unwrap(),
        "completed",
        "as_of_rating status: {body:?}"
    );

    // series_grouped_families: FamilyComparisonDto with families array
    let sgf = &backtest["series_grouped_families"];
    assert!(
        sgf.is_object(),
        "series_grouped_families should be object: {body:?}"
    );
    let sgf_families = sgf["families"].as_array().unwrap();
    let sgf_status = sgf["status"].as_str().unwrap();
    assert!(
        matches!(sgf_status, "completed" | "insufficient_history"),
        "series_grouped_families status: {body:?}"
    );
    if sgf_status == "completed" {
        assert!(
            !sgf_families.is_empty(),
            "completed series_grouped_families must have families: {body:?}"
        );
    }
    // Validate MAE/RMSE in families
    for family in sgf_families {
        if family["test_mae"].is_number() {
            let mae = family["test_mae"].as_f64().unwrap();
            assert!(
                mae >= 0.0,
                "family test_mae should be non-negative: {body:?}"
            );
        }
        if family["test_rmse"].is_number() {
            let rmse = family["test_rmse"].as_f64().unwrap();
            assert!(
                rmse >= 0.0,
                "family test_rmse should be non-negative: {body:?}"
            );
        }
    }

    // confounding: ConfoundingReportDto with straddling metrics
    let confounding = &backtest["confounding"];
    assert!(
        confounding.is_object(),
        "confounding should be object: {body:?}"
    );
    assert!(
        confounding["straddling_series"].as_i64().unwrap() >= 0,
        "straddling_series count: {body:?}"
    );
    // Validate all confounding fields are present and non-negative
    assert!(
        confounding["straddling_rows"].as_i64().unwrap() >= 0,
        "straddling_rows count: {body:?}"
    );
    assert!(
        confounding["held_out_rows"].as_i64().unwrap() >= 0,
        "held_out_rows count: {body:?}"
    );
    assert!(
        confounding["held_out_rows_with_creator_and_tag_evidence"]
            .as_i64()
            .unwrap()
            >= 0,
        "held_out_rows_with_creator_and_tag_evidence count: {body:?}"
    );
    assert!(
        confounding["merged_identity_features"].as_i64().unwrap() >= 0,
        "merged_identity_features count: {body:?}"
    );
    // series_grouped_minus_chronological_test_mae may be null when insufficient folds
    // The value is grouped MAE minus chronological MAE, which can legitimately be
    // negative when chronological performs better.
    if let Some(mae) = confounding["series_grouped_minus_chronological_test_mae"].as_f64() {
        assert!(
            mae.is_finite(),
            "series_grouped_minus_chronological_test_mae must be finite: {body:?}"
        );
    }

    // The tag evidence must drive the selected family: either tag-only wins,
    // or the combined family (which includes tags) wins on validation.
    let selected_family = retrospective["selected_family"].as_str().unwrap();
    assert!(
        matches!(selected_family, "tag_only" | "combined"),
        "tag-driven scenario should select a tag-capable family, got {selected_family}"
    );
    let families = retrospective["families"].as_array().unwrap();
    let tag_only = families
        .iter()
        .find(|family| family["family"] == "tag_only")
        .expect("tag_only family should be evaluated");
    let tag_only_model = tag_only["model"].as_str().unwrap();
    assert!(
        tag_only_model.contains("tag"),
        "tag_only family should use a tag model, got {tag_only_model}"
    );
    let selected = families
        .iter()
        .find(|family| family["family"] == selected_family)
        .expect("selected family should be present");
    let model_str = body["model"].as_str().unwrap();
    assert_eq!(
        model_str,
        selected["model"].as_str().unwrap(),
        "prediction model should match the validation-selected family model"
    );
    assert!(
        model_str.contains("tag") || model_str.starts_with("combined"),
        "tag-driven scenario should select a tag-capable model, got {model_str}"
    );
    let backtest_model = body["backtest"]["model"].as_str().unwrap();
    assert_eq!(
        backtest_model, model_str,
        "backtest model should match the prediction model"
    );
}
