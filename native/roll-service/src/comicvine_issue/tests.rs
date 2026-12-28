use super::*;
use serde_json::json;
#[test]
fn creator_merging_preserves_provider_roles_and_anonymous_rows() {
    let metadata = json!({"creator_credits":[
        {"id":1,"name":"Jamie Delano","role":"writer"},
        {"id":1,"name":"Jamie Delano","role":"writer, co-plotter"},
        {"name":"Unknown","role":"artist"}
    ]});
    let people = creators(&metadata);
    assert_eq!(people.len(), 2);
    assert_eq!(people[0].roles, vec!["writer", "co-plotter"]);
    assert_eq!(people[1].creator_id, None);
}
#[test]
fn default_metadata_query_has_no_related_issue_scans() {
    assert!(CORE_READ_SQL.contains("JOIN me ON me.user_id=t.user_id"));
    assert!(CORE_READ_SQL.contains("'metadata',metadata, 'needs_repair',needs_repair"));
    assert!(CORE_READ_SQL.contains("'publisher',publisher"));
    // Issue identity plus the owned thread's confirmed series identity for
    // the canonical publisher; there is still no per-related-issue scan.
    assert_eq!(CORE_READ_SQL.matches("JOIN external_identities").count(), 2);
    assert!(CORE_READ_SQL.contains("thread_external_series_mappings"));
    // The thread series lookup only applies to the exact issue's provider
    // volume; a corrected issue from another run keeps its own series.
    assert!(CORE_READ_SQL.contains("series.external_id=("));
    assert!(CORE_READ_SQL.contains("ei.metadata_json::jsonb->'volume'->>'id'"));
    // The issue publisher fallback is a sibling of the series lookup (after
    // its closing subquery), so an issue-only mapping still resolves it.
    let series_lookup = CORE_READ_SQL
        .find("FROM thread_external_series_mappings")
        .expect("series lookup");
    let issue_fallback = CORE_READ_SQL
        .find("NULLIF(CASE WHEN jsonb_typeof(ei.metadata_json::jsonb->'publisher')")
        .expect("issue publisher fallback");
    assert!(
        issue_fallback > series_lookup,
        "the issue publisher fallback must not be nested inside the series lookup"
    );
    assert!(!CORE_READ_SQL.contains("LATERAL"));
    assert!(!CORE_READ_SQL.contains("count(DISTINCT"));
    assert!(READ_SQL.contains("JOIN LATERAL"));
    assert!(READ_SQL.contains("'publisher',publisher"));
    assert!(!IntelligenceQuery::default().include_related);
}

#[test]
fn read_is_owner_scoped_and_never_enqueues_background_work() {
    assert!(READ_SQL.contains("JOIN me ON me.user_id=t.user_id"));
    assert!(READ_SQL.contains("'needs_repair',needs_repair"));
    assert!(!READ_SQL.contains("INSERT INTO comicvine_metadata_refresh_requests"));
    assert!(!READ_SQL.contains("ON CONFLICT (external_identity_id) DO UPDATE"));
    assert!(!READ_SQL.contains("comicvine_metadata_refresh_requests"));
    assert_eq!(as_id(&json!("29319")), Some(29319));
}
#[test]
fn deep_refresh_timestamp_comparisons_use_utc_text_on_both_sides() {
    // Metadata is JSON text, but now() yields timestamptz.
    // Mixing them is a PostgreSQL 42883 error on every intelligence read.
    assert_eq!(
        READ_SQL
            .matches("LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char(")
            .count(),
        3,
        "both fallback freshness branches must use UTC text thresholds"
    );
    assert!(
        !READ_SQL.contains("m.metadata->>'deep_metadata_refreshed_at' <= now()"),
        "never compare JSON text directly with a PostgreSQL timestamp"
    );
}

#[test]
fn malformed_credit_fields_never_reach_jsonb_array_length() {
    // PostgreSQL does not guarantee short-circuit evaluation of AND.
    // jsonb_array_length on JSON null, an object, or a scalar raises an
    // error and turns the ComicVine intelligence endpoint into HTTP 500.
    // Every call must receive CASE-normalized arrays, including when
    // provider metadata is missing or malformed.
    assert_eq!(
        READ_SQL
            .matches("jsonb_array_length(CASE WHEN jsonb_typeof(")
            .count(),
        8,
        "all credit-length checks must handle non-array JSON safely"
    );
    assert!(
        !READ_SQL.contains("jsonb_array_length(COALESCE("),
        "COALESCE cannot protect against non-array JSON values"
    );
    assert!(
        !READ_SQL.contains("jsonb_array_length(m.metadata->"),
        "never call array_length directly on untrusted provider JSON"
    );
}

#[test]
fn empty_credits_use_seven_day_recheck_and_provider_revision() {
    // Reader policy must mirror comicvine_provider::needs_provider_fetch.
    assert!(
        READ_SQL.contains("interval '7 days'"),
        "empty credits need a 7-day recheck, not a 30-day lock"
    );
    assert!(
        READ_SQL.contains("interval '30 days'"),
        "complete rows keep the 30-day window"
    );
    assert!(!READ_SQL.contains("comicvine_metadata_refresh_requests"));
    assert!(
        READ_SQL.contains("date_last_updated"),
        "provider revision must be compared against the deep fetch"
    );
    // Malformed/absent credit arrays count as empty (safe direction).
    assert!(READ_SQL.contains("jsonb_typeof"));
    // Both freshness branches (provider_updated_at and updated_at) must use
    // the same NOT (has credits) predicate: a row has credits iff either
    // creator_credits or person_credits is non-empty (R1 regression).
    // Two NOT (has credits) sub-conditions per branch x 2 branches = 4.
    assert_eq!(
        READ_SQL.matches("NOT (").count(),
        4,
        "both branches must use NOT (has credits)"
    );
}
#[test]
fn credited_rows_refresh_after_30_days() {
    // Both freshness branches must allow a credited row with a 31-day-old
    // deep_metadata_refreshed_at to be considered stale, i.e., the 30-day
    // window must not be guarded by a NOT(has credits) predicate.
    assert!(
        READ_SQL.contains("m.metadata->>'deep_metadata_refreshed_at' IS NOT NULL\n          AND LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days'"),
        "30-day refresh must apply to credited rows"
    );
    // Count only the deep-metadata freshness branches; the enqueue
    // completed_at window is a separate 30-day retry guard.
    assert_eq!(
        READ_SQL
            .matches("LEFT(m.metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days'")
            .count(),
        2,
        "two 30-day freshness branches, one per freshness path"
    );
}
#[test]
fn seven_creators_read_through_production_path() {
    // Issue #24 shape: seven person credits. The production read path is
    // creators() -> response(), not cached_has_credits alone. Confirm all
    // seven creators survive the merge, including role merging.
    let seven = (1..=7)
        .map(|i| json!({"id": i, "name": format!("Creator {i}"), "role": "writer"}))
        .collect::<Vec<_>>();
    let metadata = json!({"person_credits": seven});
    let people = creators(&metadata);
    assert_eq!(people.len(), 7);
    assert_eq!(people[0].name, "Creator 1");
    assert_eq!(people[6].name, "Creator 7");
    assert_eq!(people[6].creator_id, Some(7));
    // Wire projection through response() preserves all seven.
    let mapped = Mapped {
        external_id: "1196188".into(),
        external_url: None,
        publisher: None,
        metron: None,
        metadata: json!({
            "name": "Issue 24", "volume": {"id": 1, "name": "Absolute Superman"},
            "person_credits": seven,
            "cover_date": "2026-01-01", "store_date": "2026-01-01",
            "raw_provider_payload": {"id": 1, "name": "Issue 24", "issue_number": "24",
                "cover_date": "2026-01-01", "store_date": "2026-01-01", "image": {},
                "volume": {"id": 1, "name": "Absolute Superman"},
                "person_credits": seven, "character_credits": [], "team_credits": [],
                "story_arc_credits": [], "date_last_updated": "2026-01-01T00:00:00+00:00"}
        }),
        needs_repair: false,
    };
    let wire = serde_json::to_value(response(
        mapped,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    ))
    .unwrap();
    assert_eq!(wire["creators"].as_array().unwrap().len(), 7);
    assert_eq!(wire["metadata_status"], "complete");
}
#[test]
fn render_the_existing_issue_intelligence_shape() {
    let mapped = Mapped {
        external_id: "29319".into(),
        external_url: None,
        publisher: Some("DC Comics".into()),
        metron: None,
        metadata: json!({"name":"Going For It","volume":{"id":1,"name":"Hellblazer"},
            "creator_credits":[{"id":1,"name":"Jamie Delano"}],
            "cover_date":"1988-03-01","store_date":"1988-03-24"}),
        needs_repair: true,
    };
    let wire = serde_json::to_value(response(
        mapped,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    ))
    .unwrap();
    assert_eq!(wire["creators"][0]["name"], "Jamie Delano");
    assert_eq!(wire["metadata_status"], "needs_hydration");
    assert!(wire["story_arcs"].is_array());
    assert!(wire["related_characters"].is_array());
    assert!(wire["related_teams"].is_array());
    assert!(wire["related_creators"].is_array());
    assert_eq!(wire["series_name"], "Hellblazer");
    assert_eq!(wire["publisher"], "DC Comics");
    assert!(wire.get("metron").is_none());
}

#[test]
fn metron_facts_are_included_on_the_comic_details_wire_when_known() {
    let mapped = Mapped {
        external_id: "29319".into(),
        external_url: None,
        publisher: None,
        metron: Some(crate::metron_facts::MetronIssueFactsResponse {
            metron_issue_id: 9001,
            price: Some("3.99".into()),
            page_count: Some(32),
            barcode: Some("001234567890".into()),
            variants: vec![9002],
            reprints: vec![9100],
        }),
        metadata: json!({"name":"Going For It","issue_number":"1"}),
        needs_repair: false,
    };
    let wire = serde_json::to_value(response(
        mapped,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    ))
    .unwrap();
    assert_eq!(wire["metron"]["price"], "3.99");
    assert_eq!(wire["metron"]["barcode"], "001234567890");
    assert_eq!(wire["metron"]["variants"], json!([9002]));
    assert_eq!(wire["metron"]["reprints"], json!([9100]));
}

#[test]
fn related_discovery_groups_are_owner_scoped_and_bounded() {
    assert!(READ_SQL.contains("character_refs"));
    assert!(READ_SQL.contains("character_related"));
    assert!(READ_SQL.contains("team_refs"));
    assert!(READ_SQL.contains("creator_refs"));
    // Owner isolation: every related projection joins the authenticated user.
    assert!(
        READ_SQL.matches("JOIN me ON me.user_id=t.user_id").count() >= 4,
        "story arcs and character/team/creator discovery must all be owner-scoped"
    );
    // Bounded queries.
    assert!(READ_SQL.contains("ORDER BY ordinality LIMIT 10"));
    assert!(READ_SQL.contains("ORDER BY ei.external_id, ei.id LIMIT 60"));
}

#[test]
fn related_discovery_groups_render_wire_shape_with_transparent_reasons() {
    let mapped = Mapped {
        external_id: "100".into(),
        external_url: None,
        publisher: None,
        metron: None,
        metadata: json!({
            "name":"Issue 1","issue_number":"1",
            "volume":{"id":1,"name":"Alpha"},
            "character_credits":[{"id":10,"name":"Batman"}],
            "team_credits":[{"id":20,"name":"Justice League"}],
            "person_credits":[{"id":30,"name":"Writer One","role":"writer"}],
            "raw_provider_payload": {
                "id":100,"name":"Issue 1","issue_number":"1","cover_date":"2026-01-01","store_date":"2026-01-01",
                "image":{},"volume":{"id":1,"name":"Alpha"},
                "person_credits":[{"id":30,"name":"Writer One","role":"writer"}],
                "character_credits":[{"id":10,"name":"Batman"}],
                "team_credits":[{"id":20,"name":"Justice League"}],
                "story_arc_credits":[],"date_last_updated":"2026-01-01T00:00:00+00:00"
            }
        }),
        needs_repair: false,
    };
    let character_refs = vec![EntityReference {
        id: 10,
        reference: json!({"id":10,"name":"Batman","site_detail_url":"https://comicvine.example/character/10"}),
        total: 2,
    }];
    let character_related = vec![EntityRelated {
        entity_id: 10,
        external_id: "200".into(),
        external_url: Some("https://comicvine.example/issue/200".into()),
        metadata: json!({"issue_number":"2","name":"Other","volume":{"name":"Alpha"},"cover_date":"2026-02-01"}),
        comicpile_matches: vec![ComicPileMatch {
            issue_id: 5,
            thread_id: 1,
            thread_title: "Alpha".into(),
            issue_number: "2".into(),
            status: "unread".into(),
        }],
    }];
    let team_refs = vec![EntityReference {
        id: 20,
        reference: json!({"id":20,"name":"Justice League"}),
        total: 1,
    }];
    let team_related = vec![EntityRelated {
        entity_id: 20,
        external_id: "201".into(),
        external_url: None,
        metadata: json!({"issue_number":"3","name":"Team Up","volume":{"name":"Beta"}}),
        comicpile_matches: vec![],
    }];
    let creator_refs = vec![EntityReference {
        id: 30,
        reference: json!({"id":30,"name":"Writer One"}),
        total: 1,
    }];
    let creator_related = vec![EntityRelated {
        entity_id: 30,
        external_id: "202".into(),
        external_url: None,
        metadata: json!({"issue_number":"4","name":"Creator Book","volume":{"name":"Gamma"}}),
        comicpile_matches: vec![],
    }];
    let wire = serde_json::to_value(response(
        mapped,
        vec![],
        vec![],
        character_refs,
        character_related,
        team_refs,
        team_related,
        creator_refs,
        creator_related,
    ))
    .unwrap();

    assert_eq!(wire["related_characters"][0]["kind"], "character");
    assert_eq!(wire["related_characters"][0]["entity_id"], 10);
    assert_eq!(wire["related_characters"][0]["name"], "Batman");
    assert_eq!(wire["related_characters"][0]["total_related_count"], 2);
    assert_eq!(
        wire["related_characters"][0]["related_issues"][0]["comicvine_issue_id"],
        "200"
    );
    assert_eq!(
        wire["related_characters"][0]["related_issues"][0]["comicpile_matches"][0]["issue_id"],
        5
    );

    assert_eq!(wire["related_teams"][0]["kind"], "team");
    assert_eq!(wire["related_teams"][0]["name"], "Justice League");
    assert_eq!(
        wire["related_teams"][0]["related_issues"][0]["comicpile_matches"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    assert_eq!(wire["related_creators"][0]["kind"], "creator");
    assert_eq!(wire["related_creators"][0]["name"], "Writer One");
}

#[test]
fn related_discovery_groups_handle_empty_metadata() {
    let mapped = Mapped {
        external_id: "100".into(),
        external_url: None,
        publisher: None,
        metron: None,
        metadata: json!({}),
        needs_repair: false,
    };
    let wire = serde_json::to_value(response(
        mapped,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
    ))
    .unwrap();
    assert_eq!(wire["related_characters"], json!([]));
    assert_eq!(wire["related_teams"], json!([]));
    assert_eq!(wire["related_creators"], json!([]));
}

#[test]
fn issue_intelligence_is_registered_from_its_handler() {
    let doc = serde_json::to_value(contract_routes().into_openapi()).expect("contract json");
    let paths = doc["paths"].as_object().expect("paths");
    assert_eq!(
        paths.keys().collect::<Vec<_>>(),
        ["/api/v2/issues/{issue_id}/comicvine"]
    );
    let op = &paths["/api/v2/issues/{issue_id}/comicvine"]["get"];
    assert_eq!(op["operationId"], "issue_intelligence");
    assert_eq!(op["security"], json!([{"HTTPBearer": []}]));
    let params: Vec<_> = op["parameters"]
        .as_array()
        .expect("parameters")
        .iter()
        .map(|p| {
            (
                p["name"].as_str().unwrap_or_default(),
                p["in"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(params, [("issue_id", "path"), ("include_related", "query")]);
}

#[test]
fn retired_v1_comicvine_reads_stay_out_of_the_published_contract() {
    let doc = crate::openapi::canonical_openapi();
    for retired in [
        "/api/v1/issues/{issue_id}/comicvine",
        "/api/v1/comicvine/series/{comicvine_volume_id}/import-status",
    ] {
        assert!(
            !doc.paths.paths.contains_key(retired),
            "{retired} is retired (#5958)"
        );
    }
    assert!(doc
        .paths
        .paths
        .contains_key("/api/v2/issues/{issue_id}/comicvine"));
    assert!(doc
        .paths
        .paths
        .contains_key("/api/v2/comicvine/series/{comicvine_volume_id}/import-status"));
}
