use super::tests::fixture_library;
use super::*;

#[test]
fn metric_drilldowns_preserve_calculation_and_pagination_semantics() {
    let library = fixture_library();
    let average = build_drilldown(
        &library,
        7,
        "creator:7",
        "average-rating",
        None,
        None,
        None,
        1,
        50,
    )
    .expect("average");
    assert_eq!(average.total_count, 3);
    assert_eq!(
        average.calculation.formula,
        "12 total rating points ÷ 3 rated issues = 4.00★"
    );
    assert!(average.calculation.percentage.is_some());
    let median = build_drilldown(
        &library,
        7,
        "creator:7",
        "median-rating",
        None,
        None,
        None,
        1,
        50,
    )
    .expect("median");
    assert_eq!(
        median.calculation.formula,
        "3 rated issues sorted by rating\nmiddle value (#2) = 4★"
    );
    assert_eq!(
        median
            .included_issues
            .iter()
            .filter(|row| row.exclusion_reason.as_deref() == Some("Median observation"))
            .count(),
        1
    );
    let five_star = build_drilldown(
        &library,
        7,
        "creator:7",
        "five-star-rate",
        None,
        None,
        None,
        1,
        50,
    )
    .expect("five star");
    assert_eq!(five_star.total_count, 1);
    assert_eq!(
        five_star.calculation.formula,
        "1 five-star ratings ÷ 3 rated issues = 33.3%"
    );
    let distribution = build_drilldown(
        &library,
        7,
        "creator:7",
        "rating-distribution",
        None,
        Some("4.0"),
        None,
        1,
        50,
    )
    .expect("distribution");
    assert_eq!(distribution.rating_value.as_deref(), Some("4.0"));
    assert_eq!(distribution.bucket_count, Some(1));
    assert_eq!(distribution.bucket_percentage, Some(33.33));
    let unread = build_drilldown(
        &library,
        7,
        "creator:7",
        "unread-count",
        None,
        None,
        None,
        1,
        50,
    )
    .expect("unread");
    assert_eq!(unread.total_count, 1);
    let role = build_drilldown(
        &library,
        7,
        "creator:7",
        "role-stats",
        Some("writer"),
        None,
        None,
        1,
        50,
    )
    .expect("role");
    assert_eq!(role.role_issue_count, Some(5));
    assert_eq!(role.role_rated_issue_count, Some(3));
    let series = build_drilldown(
        &library,
        7,
        "creator:7",
        "series-stats",
        None,
        None,
        Some("thread:10"),
        1,
        50,
    )
    .expect("series");
    assert_eq!(series.series_issue_count, Some(2));
    assert_eq!(series.series_title.as_deref(), Some("Series A"));
    let second_page = build_drilldown(
        &library,
        7,
        "creator:7",
        "average-rating",
        None,
        None,
        None,
        2,
        1,
    )
    .expect("paged");
    assert_eq!(second_page.pagination.total_pages, 3);
    assert_eq!(second_page.pagination.next_page_token, Some(3));
    assert!(build_drilldown(
        &library,
        7,
        "creator:7",
        "not-a-metric",
        None,
        None,
        None,
        1,
        50
    )
    .is_err());
}

#[test]
fn validation_errors_use_the_python_contract() {
    assert_eq!(
        validate_comparison_keys(Some("creator:7"))
            .unwrap_err()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        validate_summary_keys(Some("creator:not-a-number"))
            .unwrap_err()
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        build_drilldown(
            &library_fixture_without_creator(),
            7,
            "creator:7",
            "average-rating",
            None,
            None,
            None,
            1,
            50
        )
        .unwrap_err()
        .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        page_params(Some(0), None, 20, 50).unwrap_err().detail(),
        "Validation failed"
    );
    assert_eq!(
        page_params(None, Some(-1), 20, 50).unwrap_err().detail(),
        "Validation failed"
    );
    assert_eq!(
        drilldown_page(Some(0), None).unwrap_err().detail(),
        "Validation failed"
    );
    assert_eq!(
        drilldown_page(Some(1), Some(201)).unwrap_err().detail(),
        "Validation failed"
    );
}

fn library_fixture_without_creator() -> CreatorLibrary {
    let mut library = fixture_library();
    library.credits.clear();
    library
}

#[test]
fn creators_operations_are_registered_from_their_handlers() {
    let doc = serde_json::to_value(super::contract_routes().into_openapi()).unwrap();
    let mut ids = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        // Affinity (#7023) registers from its handler in this module
        // but owns an issues-family path and tag; every other
        // operation here is a creators path.
        let is_affinity = path == "/api/v2/issues/{issue_id}/affinity";
        assert!(
            path.starts_with("/api/v2/creators") || is_affinity,
            "{path}"
        );
        for operation in item.as_object().unwrap().values() {
            assert_eq!(
                operation["tags"][0],
                if is_affinity { "issues" } else { "creators" },
                "{path}"
            );
            assert!(operation["security"][0].get("HTTPBearer").is_some());
            ids.push(operation["operationId"].as_str().unwrap().to_string());
        }
    }
    ids.sort();
    assert_eq!(
        ids,
        [
            "creators_compare",
            "creators_detail",
            "creators_discoveries",
            "creators_list",
            "creators_metric_drilldown",
            "creators_rating_distribution_drilldown",
            "creators_role_drilldown",
            "creators_series_drilldown",
            "creators_series_issues",
            "creators_summaries",
            "creators_team_chemistry",
            "issue_affinity",
        ]
    );
}
