use serde_json::{json, Value};

/// The 21 measured key/type pairs that #7642 shares with issue mappings
/// (#7641's production preflight): `verified` string 23, `approved_by_user`
/// boolean 23, `number` string 18, `source_url` string 11,
/// `user_confirmed_read_date` string 6, `work` string 3, `corrected_at`
/// string 3, `verified_from` string 3, `verified_external_issue_url`
/// string 3, `note` string 3, `edition` string 3, `external_issue_id`
/// string 3, `verified_on` string 3, `url` string 2, `owner_repair` string 2,
/// `checked_at` string 2, `local_issue_label` string 1, `date` string 1,
/// `prior_status_6517` string 1, `provider_issue_number` string 1,
/// `provider_volume_id` number 1.
fn unknown_keys_document() -> Value {
    json!({
        "verified": "owner",
        "approved_by_user": true,
        "number": "7",
        "source_url": "https://example.test/source",
        "user_confirmed_read_date": "2026-01-02",
        "work": "Batman",
        "corrected_at": "2026-12-01T00:00:00Z",
        "verified_from": "comicvine",
        "verified_external_issue_url": "https://example.test/issue",
        "note": "checked by owner",
        "edition": "deluxe",
        "external_issue_id": "4050-1",
        "verified_on": "2026-12-02",
        "url": "https://example.test/url",
        "owner_repair": "yes",
        "checked_at": "2026-12-03T00:00:00Z",
        "local_issue_label": "m1",
        "date": "2026-12-04",
        "prior_status_6517": "read",
        "provider_issue_number": "12",
        "provider_volume_id": 4050
    })
}

/// Every measured key and type variant for this source: the shared evidence
/// keys (#7641's inventory), the 21 shared unknown key/type pairs, the two
/// #7642 keys (`proof`, `confirmed_issue_mapping_ids`), the one-off repair
/// notes (`repair`, `precedence_6517`, `repair_6517_20261217`), JSON nulls, the
/// mixed id types, and an empty document.
pub fn fixtures() -> Vec<(Value, Value)> {
    let full = json!({
        "thread_id": 76420, "source": "comicvine", "volume_id": 4050,
        "issue_label": "#1", "match_method": "volume_issue_number",
        "rich_metadata_ingested": true, "source_path": "lists/a.cbl",
        "source_position": 3, "comicvine_volume_id": 4050,
        "comicvine_issue_id": 97601, "repository": "DieselTech/CBL",
        "position": 7, "revision_sha": "abc123", "content_hash": "f00d"
    });
    let scored = json!({
        "title_score": 0.875, "thread_title": "Global Evidence Thread",
        "year_compatible": false, "verification": "owner_reviewed",
        "prior_pointer": 12345
    });
    let source_row = json!({
        "source_release_date": "2020-05-01", "source_row": 12,
        "source_title": "Evidence #1", "locg_logical_id": "locg-9",
        "series_external_id": "4050-7", "issue_number": "1",
        "read_via_reprint": "Absolute Reprint Collection", "source_list_id": 31,
        "reason": "declared order", "restores_declared_run": 76420
    });
    let notes = json!({
        "source": "repair",
        "repair": "moved after #6517 review",
        "precedence_6517": {"winner": "series", "loser_id": 77, "nested": {"a": [1, 2]}},
        "repair_6517_20261217": {"before": null, "after": "4000-1"}
    });
    let confirmed = json!({
        "proof": "comicvine:4050-97601 confirmed by owner",
        "confirmed_issue_mapping_ids": [86423, 86421, 86423],
        "number": "7"
    });
    let unknown = unknown_keys_document();
    vec![
        (full.clone(), full),
        (scored.clone(), scored),
        (source_row.clone(), source_row),
        (notes.clone(), notes),
        (confirmed.clone(), confirmed),
        (
            json!({"confirmed_issue_mapping_ids": ["86422"]}),
            json!({"confirmed_issue_mapping_ids": [86422]}),
        ),
        (
            json!({"confirmed_issue_mapping_ids": [86421, 999999]}),
            json!({"confirmed_issue_mapping_ids": [86421, 999999]}),
        ),
        (
            json!({"volume_id": "4050", "comicvine_issue_id": "97602"}),
            json!({"volume_id": 4050, "comicvine_issue_id": 97602}),
        ),
        (
            json!({"method": "title_year"}),
            json!({"match_method": "title_year"}),
        ),
        (
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
            json!({"method": "legacy", "match_method": "volume_issue_number"}),
        ),
        (
            json!({"prior_pointer": null, "thread_id": null, "proof": null,
                   "confirmed_issue_mapping_ids": null}),
            json!({"prior_pointer": null, "thread_id": null, "proof": null,
                   "confirmed_issue_mapping_ids": null}),
        ),
        (json!({"issue_number": 1}), json!({"issue_number": "1"})),
        (json!({"thread_id": 999999}), json!({"thread_id": 999999})),
        (json!({}), json!({})),
        (
            json!({"thread_id": 76420, "title_score": "0.5"}),
            json!({"thread_id": 76420, "title_score": 0.5}),
        ),
        (
            json!({"provider_volume_id": 4050}),
            json!({"provider_volume_id": 4050}),
        ),
        (unknown.clone(), unknown),
    ]
}
