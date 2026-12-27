//! Unit tests for `catalog_commit` (moved from `catalog_commit.rs`, #7428).

use super::*;

#[test]
fn catalog_operations_are_registered_from_their_handlers() {
    for (router, path, method, operation_id) in [
        (
            contract_routes(),
            "/api/v2/series-mapping-commits",
            "post",
            "commit_series_mapping",
        ),
        (
            crate::cbl_candidates_v2::contract_routes(),
            "/api/v2/reading-lists/{list_id}/cblCandidates",
            "get",
            "get_reading_list_cbl_candidates",
        ),
    ] {
        let doc = serde_json::to_value(router.into_openapi()).expect("contract json");
        let paths = doc["paths"].as_object().expect("paths");
        assert_eq!(paths.keys().collect::<Vec<_>>(), [path]);
        let op = &paths[path][method];
        assert_eq!(op["operationId"], operation_id);
        assert_eq!(op["security"], serde_json::json!([{"HTTPBearer": []}]));
    }
}

#[test]
fn queue_bootstrap_requires_unique_roster_numbers() {
    let local = vec![
        serde_json::json!({"issue_id":1, "issue_number":"1", "thread_id":7, "thread_title":"Batman",
            "current_mapping_status":null, "provider":null, "external_id":null}),
        serde_json::json!({"issue_id":2, "issue_number":"2", "thread_id":7, "thread_title":"Batman",
            "current_mapping_status":null, "provider":null, "external_id":null}),
        serde_json::json!({"issue_id":3, "issue_number":"2", "thread_id":7, "thread_title":"Batman",
            "current_mapping_status":null, "provider":null, "external_id":null}),
        serde_json::json!({"issue_id":4, "issue_number":"Annual 1", "thread_id":7, "thread_title":"Batman",
            "current_mapping_status":null, "provider":null, "external_id":null}),
    ];
    let roster = vec![
        serde_json::json!({"issue_id":3001,"issue_number":"1","external_id":"3001",
            "provider":"comicvine","thread_id":null,"_roster_only":true}),
        serde_json::json!({"issue_id":3002,"issue_number":"2","external_id":"3002",
            "provider":"comicvine","thread_id":null,"_roster_only":true}),
        serde_json::json!({"issue_id":3003,"issue_number":"3","external_id":"3003",
            "provider":"comicvine","thread_id":null,"_roster_only":true}),
    ];
    let mut counts = empty_counts();
    let plan = classify_queue_bootstrap_rows(&local, &roster, "comicvine", &mut counts);
    assert_eq!(plan[0]["row_id"], "issue:1");
    assert_eq!(plan[0]["classification"], "safe_exact_match");
    assert_eq!(plan[0]["external_id"], "3001");
    assert_eq!(plan[1]["classification"], "needs_review_ambiguous");
    assert_eq!(plan[2]["classification"], "needs_review_ambiguous");
    assert_eq!(plan[3]["classification"], "excluded_special");
    assert_eq!(plan[4]["row_id"], "roster:3002");
    assert_eq!(plan[5]["row_id"], "roster:3003");
    assert_eq!(counts["safe_exact_match"], 1);
    assert_eq!(counts["needs_review_ambiguous"], 2);
    assert_eq!(counts["excluded_special"], 1);
    assert_eq!(counts["unresolved"], 2);
    assert_eq!(derive_scope_key(&plan, 1).as_deref(), Some("exact:1:1"));
}

#[test]
fn fresh_provider_roster_uses_roster_ids_not_comicpile_issue_ids() {
    let roster = vec![
        serde_json::json!({"issue_id":4001,"issue_number":"1","thread_id":null,
            "_roster_only":true,"provider":"comicvine","external_id":"4001"}),
        serde_json::json!({"issue_id":4002,"issue_number":"1","thread_id":null,
            "_roster_only":true,"provider":"comicvine","external_id":"4002"}),
        serde_json::json!({"issue_id":4003,"issue_number":"2","thread_id":null,
            "_roster_only":true,"provider":"comicvine","external_id":"4003"}),
    ];
    let mut counts = empty_counts();
    let rows = classify_rows(&roster, "comicvine", "1", &mut counts);
    assert_eq!(rows[0]["row_id"], "roster:4001");
    assert_eq!(rows[0]["classification"], "needs_review_ambiguous");
    assert_eq!(rows[1]["classification"], "needs_review_ambiguous");
    assert_eq!(rows[2]["classification"], "unresolved");
    assert!(derive_scope_key(&rows, 12).is_none());

    let mut counts = empty_counts();
    let rows = classify_rows(&roster, "comicvine", "2", &mut counts);
    assert_eq!(rows[2]["classification"], "safe_exact_match");
    assert_eq!(derive_scope_key(&rows, 12).as_deref(), Some("exact:12:2"));
}

#[test]
fn canonical_json_matches_python_sort_keys_default_separators() {
    let v = serde_json::json!({"b": 1, "a": 2});
    assert_eq!(canonical_json(&v), r#"{"a": 2, "b": 1}"#);
    let unicode = serde_json::json!({"issue_numbers": ["Été", "🦇"]});
    assert_eq!(
        canonical_json(&unicode),
        r#"{"issue_numbers": ["\u00c9t\u00e9", "\ud83e\udd87"]}"#
    );
}

/// #5851: a preview token carries float timestamps. Without serde_json's
/// `float_roundtrip`, parsing the token truncates the last decimal digit,
/// so the commit re-signs a different payload and rejects a valid preview
/// as `invalid_preview_token` for a real reader.
#[test]
fn canonical_json_preserves_float_timestamps_through_token_round_trip() {
    let payload = serde_json::json!({
        "issued_at": 1_795_710_842.8638973_f64,
        "expires_at": 1_795_711_442.8638973_f64,
        "user_id": 9001,
    });
    let wire = serde_json::to_string(&payload).expect("token payload JSON");
    let parsed: Value = serde_json::from_str(&wire).expect("parse token payload");
    assert_eq!(canonical_json(&payload), canonical_json(&parsed));
    let signature_at_issue =
        hmac_sha256_hex("synthetic-native-test", &canonical_json(&payload))
            .expect("sign issued payload");
    let signature_at_verify =
        hmac_sha256_hex("synthetic-native-test", &canonical_json(&parsed))
            .expect("sign parsed payload");
    assert_eq!(
        signature_at_issue, signature_at_verify,
        "a signed preview must survive the token's JSON round trip"
    );
}

#[test]
fn request_fingerprint_key_order() {
    let fp = request_fingerprint("tok", &["issue:1".to_string()]);
    // approved_row_ids sorts before preview_token
    let expected_material = r#"{"approved_row_ids":["issue:1"],"preview_token":"tok"}"#;
    assert_eq!(fp, sha256_hex(expected_material));
}

#[test]
fn catalog_inline_hydration_budget_matches_request_deadline() {
    assert_eq!(
        inline_hydration_budget(Duration::ZERO),
        Duration::from_secs(3)
    );
    assert_eq!(
        inline_hydration_budget(Duration::from_secs(7)),
        Duration::from_millis(1500)
    );
    assert!(inline_hydration_budget(Duration::from_secs(9)).is_zero());
    // #8021: an explicit refresh may use the full window a save caps at 3s.
    assert_eq!(
        explicit_refresh_budget(Duration::ZERO),
        Duration::from_millis(8500)
    );
    assert_eq!(
        explicit_refresh_budget(Duration::from_secs(5)),
        Duration::from_millis(3500)
    );
    assert!(explicit_refresh_budget(Duration::from_secs(9)).is_zero());
}

#[test]
fn plan_digest_format() {
    let rows = vec![serde_json::json!({
        "row_id": "issue:1", "issue_id": 1, "issue_number": "1", "classification": "safe_exact_match",
        "current_mapping_status": null, "provider": "comicvine", "external_id": "99",
        "thread_id": 5, "metadata_refresh_required": false
    })];
    let d = plan_state_digest(
        "comicvine",
        "123",
        1,
        Some("exact:1:1"),
        "exact_match_found",
        &rows,
        "confirmed_origin",
    );
    let expected_parts = "mode=confirmed_origin\nprovider=comicvine\nseries=123\norigin=1\nscope=exact:1:1\nbasis=exact_match_found\nissue:1|1|safe_exact_match||comicvine|99|5|False";
    assert_eq!(d, sha256_hex(expected_parts));
}

/// The commit path revalidates the Python-signed preview token, so the
/// digest it recomputes must equal Python's `_plan_state_digest` for the
/// same plan — including provider-inventory rows, whose `row_id` carries
/// the `roster:` prefix while Python binds the digest to `issue:{pid}`.
/// Expected values were produced by the production Python implementation
/// (stdlib only) for a 33-issue unconfirmed New Teen Titans (1980) thread
/// whose volume also holds the unmatched issues 34 and 35.
#[test]
fn plan_digest_matches_python_with_inventory_rows() {
    let mut rows = Vec::new();
    for i in 1..=33_i32 {
        rows.push(serde_json::json!({
            "row_id": format!("issue:{}", 1000 + i),
            "issue_id": 1000 + i,
            "issue_number": i.to_string(),
            "classification": "safe_exact_match",
            "current_mapping_status": null,
            "provider": "comicvine",
            "external_id": (5000 + i).to_string(),
            "thread_id": 77,
            "metadata_refresh_required": false,
        }));
    }
    for (pid, number) in [(6001_i32, "34"), (6002_i32, "35")] {
        rows.push(serde_json::json!({
            "row_id": format!("roster:{pid}"),
            "issue_id": pid,
            "issue_number": number,
            "classification": "unresolved",
            "current_mapping_status": "unresolved",
            "provider": "comicvine",
            "external_id": pid.to_string(),
            "thread_id": null,
            "metadata_refresh_required": false,
        }));
    }
    let d = plan_state_digest(
        "comicvine",
        "4321",
        1010,
        Some("exact:1010:1"),
        "queue_thread_bootstrap_exact_match",
        &rows,
        "queue_thread_bootstrap",
    );
    assert_eq!(
        d,
        "17ea328f47d86dd188f55764fe21f460eaa88650656c7ab7657c7550bf3de0a3"
    );
}

#[test]
fn python_preview_token_verifies_in_rust() {
    let token = r#"{"payload": {"user_id": 1, "provider": "comicvine", "provider_series_external_id": "4321", "origin_issue_id": 1010, "scope_key": "exact:1010:1", "issue_numbers": ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32", "33", "34", "35"], "classification_digest": "17ea328f47d86dd188f55764fe21f460eaa88650656c7ab7657c7550bf3de0a3", "scope_mode": "queue_thread_bootstrap", "issued_at": 1700000000.0, "expires_at": 4100000000.0}, "signature": "55e0c0bfb4503be9038b790ee31a3e5111af3007dff3b012b6c2fb994afff620"}"#;
    let payload =
        verify_preview_token("synthetic-native-test", token, 1).expect("python-minted token");
    assert_eq!(payload["scope_key"], "exact:1010:1");
    assert_eq!(payload["scope_mode"], "queue_thread_bootstrap");
    assert_eq!(
        payload["classification_digest"],
        "17ea328f47d86dd188f55764fe21f460eaa88650656c7ab7657c7550bf3de0a3"
    );
    // Tampering invalidates the signature.
    let tampered = token.replace("exact:1010:1", "exact:1010:2");
    assert!(verify_preview_token("synthetic-native-test", &tampered, 1).is_err());
    // A different user cannot replay the preview.
    assert!(verify_preview_token("synthetic-native-test", token, 2).is_err());
}
