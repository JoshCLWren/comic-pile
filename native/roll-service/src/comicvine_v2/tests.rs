//! Focused unit tests (no database or provider required). Split from `comicvine_v2.rs` (#7428).

use super::*;
use serde_json::json;

#[test]
fn every_v2_operation_is_registered_from_its_handler() {
    let doc = serde_json::to_value(contract_routes().into_openapi()).expect("contract json");
    let paths = doc["paths"].as_object().expect("paths");
    let mut ids = Vec::new();
    for (path, item) in paths {
        for (method, op) in item.as_object().expect("path item") {
            assert!(
                path.starts_with("/api/v2/"),
                "{method} {path} is not a v2 path"
            );
            assert_eq!(
                op["security"],
                json!([{"HTTPBearer": []}]),
                "{method} {path} security"
            );
            ids.push(op["operationId"].as_str().expect("operationId").to_owned());
        }
    }
    ids.sort();
    assert_eq!(
        ids,
        [
            "apply_correction",
            "comicvine_series_issues",
            "confirm_identity",
            "get_issue_identity",
            "import_issue",
            "import_series",
            "list_corrections",
            "refresh_metadata",
            "remove_identity",
            "replace_identity",
            "resolve_input",
            "revert_correction",
            "search_series",
            "series_import_status_v2",
        ]
    );
}

#[test]
fn parses_only_canonical_issue_and_volume_urls() {
    for (raw, expected) in [
        (
            "https://comicvine.gamespot.com/foo/4000-1154070/",
            Some(ParsedResource::Issue(1154070)),
        ),
        (
            "comicvine.gamespot.com/batman/4050-148476?x=1",
            Some(ParsedResource::Volume(148476)),
        ),
        (
            "http://www.comicvine.gamespot.com/issue/4000-42/",
            Some(ParsedResource::Issue(42)),
        ),
        (
            "HTTPS://User@ComicVine.GameSpot.com:443/x/4050-7#frag",
            Some(ParsedResource::Volume(7)),
        ),
        ("https://example.com/4000-42/", None),
        ("https://comicvine.gamespot.com/5000-42/", None),
        ("https://comicvine.gamespot.com/x/4000-/", None),
        ("https://comicvine.gamespot.com/x/4000-4a/", None),
        ("ftp://comicvine.gamespot.com/x/4000-42/", None),
        ("https://comicvine.gamespot.com", None),
        ("not a url", None),
        ("   ", None),
    ] {
        assert_eq!(parse_comicvine_url(raw), expected, "{raw}");
    }
}

#[test]
fn looks_like_url_only_for_url_shaped_input() {
    assert!(looks_like_url("https://example.com"));
    assert!(looks_like_url("HTTP://example"));
    assert!(looks_like_url("httpfoo"));
    assert!(!looks_like_url("Batman 2026"));
    assert!(!looks_like_url("  "));
}

#[test]
fn roster_deadline_applies_only_to_roster_backed_reads() {
    assert!(needs_roster_deadline("/api/v2/comicvine/resolve"));
    assert!(needs_roster_deadline("/api/v2/comicvine/series/42/issues"));
    assert!(!needs_roster_deadline("/api/v2/comicvine/series//issues"));
    assert!(!needs_roster_deadline(
        "/api/v2/comicvine/series/42/import-status"
    ));
    assert!(!needs_roster_deadline("/api/v2/comicvine/search/series"));
    assert!(!needs_roster_deadline("/api/v1/comicvine/series/42/issues"));
}

/// Golden values derived line by line from Python `_coerce_provider_int`
/// and `isinstance(value, int)`.
#[test]
fn provider_ints_follow_the_python_rules() {
    for (value, coerced, strict) in [
        (json!(42), Some(42), Some(42)),
        (json!(42.0), Some(42), None),
        (json!(42.5), None, None),
        (json!("1999"), Some(1999), None),
        (json!(" 7 "), Some(7), None),
        (json!("-5"), None, None),
        (json!("+5"), None, None),
        (json!("n/a"), None, None),
        (json!(""), None, None),
        (json!(true), None, Some(1)),
        (json!(null), None, None),
    ] {
        assert_eq!(coerce_provider_int(Some(&value)), coerced, "coerce {value}");
        assert_eq!(python_int(Some(&value)), strict, "isinstance {value}");
    }
    assert_eq!(coerce_provider_int(None), None);
}

/// Python `str(issue_number) if issue_number is not None else None`
/// (#4635845117): `null` is `None`, never the text `"null"`.
#[test]
fn issue_numbers_use_python_str_semantics() {
    for (value, expected) in [
        (json!(null), None),
        (json!(""), Some("")),
        (json!("12"), Some("12")),
        (json!(12), Some("12")),
        (json!(1.5), Some("1.5")),
        (json!(true), Some("True")),
    ] {
        let row = json!({"id": 1, "issue_number": value});
        assert_eq!(
            issue_candidate(&row).unwrap().issue_number.as_deref(),
            expected,
            "candidate {value}"
        );
        let issue = json!({"issue_number": value});
        assert_eq!(
            resolved_issue(&issue, 1).unwrap().issue_number.as_deref(),
            expected,
            "resolved {value}"
        );
    }
    assert_eq!(
        issue_candidate(&json!({"id": 1})).unwrap().issue_number,
        None
    );
}

#[test]
fn search_rows_match_the_python_loop() {
    let row = search_result(&json!({
        "id": 7,
        "name": "Batman",
        "publisher": {"name": "DC"},
        "start_year": "2011",
        "count_of_issues": 52,
        "site_detail_url": "",
        "image": {"medium_url": "", "small_url": "small.jpg"}
    }))
    .expect("series result");
    assert_eq!(
        row,
        ComicVineSeriesResult {
            comicvine_volume_id: 7,
            name: "Batman".into(),
            publisher: Some("DC".into()),
            start_year: Some(2011),
            issue_count: Some(52),
            site_detail_url: Some(String::new()),
            image_url: Some("small.jpg".into()),
            match_score: None,
            evidence: Vec::new(),
            rank: None,
        }
    );
    // A string id, a missing name or a non-object row is skipped.
    assert_eq!(search_result(&json!({"id": "7", "name": "Batman"})), None);
    assert_eq!(search_result(&json!({"id": 7})), None);
    assert_eq!(search_result(&json!("row")), None);
    assert_eq!(
        search_result(&json!({"id": 7, "name": "", "publisher": "Image"}))
            .map(|row| (row.name, row.publisher)),
        Some((String::new(), Some("Image".into())))
    );
}

#[test]
fn resolved_volumes_need_an_object_with_a_name() {
    let volume = resolved_volume(
        &json!({"name": "Saga", "image": {"medium_url": "", "super_url": "super.jpg"},
                "site_detail_url": "", "start_year": "2012"}),
        9,
    )
    .expect("volume");
    assert_eq!(volume.comicvine_volume_id, 9);
    assert_eq!(volume.image_url.as_deref(), Some("super.jpg"));
    assert_eq!(volume.site_detail_url, None);
    assert_eq!(volume.start_year, Some(2012));
    assert_eq!(resolved_volume(&json!({"name": "  "}), 9), None);
    assert_eq!(resolved_volume(&json!({"name": 5}), 9), None);
    assert_eq!(resolved_volume(&json!([]), 9), None);
    assert_eq!(resolved_issue(&json!("issue"), 9), None);
}

#[test]
fn roster_candidates_keep_empty_strings_like_python() {
    let candidate = issue_candidate(&json!({
        "id": 99,
        "issue_number": 12,
        "name": "",
        "cover_date": "",
        "store_date": null,
        "image": {"small_url": "", "thumb_url": "thumb.jpg"},
        "site_detail_url": ""
    }))
    .expect("issue candidate");
    assert_eq!(
        candidate,
        ComicVineIssueCandidate {
            comicvine_issue_id: 99,
            issue_number: Some("12".into()),
            name: Some(String::new()),
            cover_date: Some(String::new()),
            store_date: None,
            image_url: Some("thumb.jpg".into()),
            site_detail_url: Some(String::new()),
        }
    );
    assert_eq!(issue_candidate(&json!({"id": "99"})), None);
}

#[test]
fn roster_pages_are_validated_like_python() {
    assert!(matches!(
        roster_page(&json!({"number_of_total_results": 5}), 9),
        Err(ProviderFailure::InvalidResponse)
    ));
    assert!(matches!(
        roster_page(&json!({"results": {}}), 9),
        Err(ProviderFailure::InvalidResponse)
    ));
    assert!(matches!(
        roster_page(&json!({"results": [{"id": 1, "volume": {"id": 10}}]}), 9),
        Err(ProviderFailure::InvalidResponse)
    ));
    assert!(matches!(
        roster_page(&json!({"results": [{"id": 1, "volume": {"id": "9"}}]}), 9),
        Err(ProviderFailure::InvalidResponse)
    ));
    let page = roster_page(
        &json!({"number_of_total_results": 3, "results": [
            {"id": 1, "volume": {"id": 9}}, {"id": 2, "volume": {"id": null}},
            {"id": 3, "volume": {"id": 9.0}}, {"id": 4}, "junk"]}),
        9,
    )
    .expect("valid page");
    assert_eq!(page.rows.len(), 4);
    assert_eq!(page.total, Some(3));
    let page = roster_page(&json!({"number_of_total_results": "3", "results": []}), 9)
        .expect("valid page");
    assert_eq!(page.total, None, "only an int total is kept");
}

#[test]
fn search_queries_are_form_encoded() {
    assert_eq!(encode_query(" saga the&x=1 "), "+saga+the%26x%3D1+");
    assert_eq!(encode_query("ü"), "%C3%BC");
}
