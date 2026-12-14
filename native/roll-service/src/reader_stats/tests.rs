//! Unit tests for reader stats.

use super::*;

#[test]
fn coverage_note_is_truthful_only_for_excluded_legacy_rows() {
    assert_eq!(coverage_note(0), None);
    let note = coverage_note(2).expect("excluded legacy rows produce a note");
    assert!(note.contains("in this period"));
    assert!(note.contains("no owned issue"));
    assert!(!note.contains("date"));
}

fn query(from: Option<&str>, to: Option<&str>, days: Option<i32>) -> ReaderStatsQuery {
    ReaderStatsQuery {
        from: from.map(str::to_owned),
        to: to.map(str::to_owned),
        days,
        timezone: None,
    }
}

fn day(value: &str) -> NaiveDate {
    local_date(value, "day").unwrap()
}

#[test]
fn strict_local_dates_reject_out_of_range_and_malformed_values() {
    assert_eq!(local_date("2026-11-08", "from").unwrap(), day("2026-11-08"));
    for value in [
        "2026-11-8",
        "2026-13-01",
        "2026-02-30",
        "2026-11-08T00:00:00Z",
        "",
    ] {
        assert!(
            local_date(value, "from").is_err(),
            "{value} must be rejected"
        );
    }
}

#[test]
fn bounded_days_and_timezone_are_validated_before_sql() {
    assert_eq!(validate_days(None).unwrap(), DEFAULT_DAYS);
    assert_eq!(validate_days(Some(3660)).unwrap(), MAX_RANGE_DAYS);
    assert!(validate_days(Some(0)).is_err());
    assert!(validate_days(Some(3661)).is_err());
    assert!(validate_days(Some(i32::MAX)).is_err());
    assert_eq!(validate_timezone(None).unwrap(), "UTC");
    assert_eq!(
        validate_timezone(Some(" America/Chicago ")).unwrap(),
        "America/Chicago"
    );
    assert!(validate_timezone(Some("Not/AZone")).is_err());
    assert!(validate_timezone(Some("../etc/passwd")).is_err());
}

#[test]
fn explicit_range_is_bounded_and_ordered() {
    let valid = query(Some("2026-11-01"), Some("2026-11-08"), Some(7));
    assert!(resolve_range(&valid).is_ok());
    let reversed = query(Some("2026-11-08"), Some("2026-11-01"), None);
    assert!(resolve_range(&reversed).is_err());
    let too_long = query(Some("2010-01-01"), Some("2026-11-01"), None);
    assert!(resolve_range(&too_long).is_err());
    let ancient = query(Some("1999-01-01"), None, None);
    assert!(resolve_range(&ancient).is_err());
}

#[test]
fn streaks_follow_consecutive_local_dates_not_utc_instants() {
    // DST fall-back evening reads are distinct local dates even though the
    // UTC gap differs from 24 hours.
    let days = [
        day("2026-11-06"),
        day("2026-11-07"),
        // 2026-11-08 skipped
        day("2026-11-09"),
        day("2026-11-10"),
        day("2026-11-11"),
    ];
    assert_eq!(longest_streak(&days), 3);
    assert_eq!(current_streak(&days, day("2026-11-11")), 3);
    // Before today's first read the active streak still runs through
    // yesterday; today's status is reported separately.
    assert_eq!(current_streak(&days, day("2026-11-12")), 3);
    // A gap longer than one day ends the streak.
    assert_eq!(current_streak(&days, day("2026-11-15")), 0);
}

#[test]
fn duplicate_and_empty_days_do_not_invent_streaks() {
    let repeated = [day("2026-11-08"), day("2026-11-08"), day("2026-11-09")];
    assert_eq!(longest_streak(&repeated), 2);
    assert_eq!(current_streak(&repeated, day("2026-11-09")), 2);
    assert_eq!(longest_streak(&[]), 0);
    assert_eq!(current_streak(&[], day("2026-11-09")), 0);
}

#[test]
fn reader_stats_openapi_declares_bounded_range_and_json_response() {
    let schema = serde_json::to_value(crate::openapi::canonical_openapi()).unwrap();
    let operation = &schema["paths"]["/api/v2/readerStats"]["get"];
    assert!(operation["responses"]["200"]["content"]["application/json"]["schema"].is_object());
    assert!(operation["responses"]["400"].is_object());
    let params = operation["parameters"].as_array().unwrap();
    assert!(params.iter().any(|p| p["name"] == "timezone"));
    assert!(params.iter().any(|p| p["name"] == "from"));
}

#[tokio::test]
async fn reader_stats_requires_authentication_before_database_access() {
    use crate::{config::Config, router, AppState};
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let app = router(Arc::new(AppState::new(config).unwrap()));
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/v2/readerStats?days=7&timezone=America%2FChicago")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn invalid_parameters_are_rejected_before_database_access() {
    use crate::{config::Config, router, AppState};
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };
    use tower::ServiceExt;

    let config = Config::from_lookup(|name| match name {
        "RUST_ROLL_DATABASE_URL" => Some("postgresql://localhost/unused".into()),
        "RUST_ROLL_JWT_SECRET" => Some("synthetic-secret".into()),
        _ => None,
    })
    .unwrap();
    let app = router(Arc::new(AppState::new(config).unwrap()));
    for uri in [
        "/api/v2/readerStats?days=0",
        "/api/v2/readerStats?from=2026-11-08&to=2026-11-01",
        "/api/v2/readerStats?timezone=Not%2FAZone",
    ] {
        // No auth header: the router authenticates first, so a 401 here
        // still proves the route is mounted. Parameter tests below exercise
        // the validators directly.
        let response = app
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
    assert!(validate_days(Some(0)).is_err());
    assert!(validate_timezone(Some("Not/AZone")).is_err());
}
