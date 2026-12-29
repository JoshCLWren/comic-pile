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
    assert!(CORE_READ_SQL.contains("'needs_repair',needs_repair"));
    assert!(CORE_READ_SQL.contains("'publisher',publisher"));
    // Typed issue + canonical series publisher from typed volumes; no per-related scan.
    assert!(CORE_READ_SQL.contains("JOIN comicvine_issues ci"));
    assert!(CORE_READ_SQL.contains("JOIN comicvine_volumes cv"));
    assert!(CORE_READ_SQL.contains("thread_external_series_mappings"));
    assert!(CORE_READ_SQL.contains("cv.comicvine_id = ci.volume_comicvine_id"));
    // The issue publisher fallback is a sibling of the series lookup.
    let series_lookup = CORE_READ_SQL
        .find("FROM thread_external_series_mappings")
        .expect("series lookup");
    let issue_fallback = CORE_READ_SQL
        .find("NULLIF(ci.publisher_name, '')")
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
            .matches("LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char(")
            .count(),
        3,
        "both fallback freshness branches must use UTC text thresholds"
    );
    assert!(
        !READ_SQL.contains("m.archive_metadata->>'deep_metadata_refreshed_at' <= now()"),
        "never compare JSON text directly with a PostgreSQL timestamp"
    );
}

#[test]
fn freshness_archive_reads_are_marked_and_limited_to_raw_payload_checks() {
    // Only archive_metadata (raw provider payload / deep fetch freshness) may remain.
    assert!(!READ_SQL.contains("ei.metadata_json::jsonb AS metadata"));
    assert!(!READ_SQL.contains("m.metadata->"));
    assert!(!READ_SQL.contains("series.metadata_json"));
    assert!(READ_SQL.contains("// metadata-json-archive-read:") || READ_SQL.contains("metadata-json-archive-read:"));
    // The only remaining metadata_json source is the archive_metadata column.
    assert!(READ_SQL.matches("metadata_json").count() >= 1);
    assert!(READ_SQL.contains("AS archive_metadata"));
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
    // Credits presence comes from typed table, not metadata_json arrays.
    assert!(READ_SQL.contains("FROM comicvine_issue_entities cie"));
    assert!(READ_SQL.contains("cie.kind = 'person'"));
    assert!(READ_SQL.contains("has_person_credits"));
}

#[test]
fn credited_rows_refresh_after_30_days() {
    assert!(
        READ_SQL.contains("m.archive_metadata->>'deep_metadata_refreshed_at' IS NOT NULL\n          AND LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days'"),
        "30-day refresh must apply to credited rows"
    );
    assert_eq!(
        READ_SQL
            .matches("LEFT(m.archive_metadata->>'deep_metadata_refreshed_at', 19) <= to_char((now() AT TIME ZONE 'UTC') - interval '30 days'")
            .count(),
        2,
        "two 30-day freshness branches, one per freshness path"
    );
}

#[test]
fn seven_creators_read_through_production_path() {
    let creators = (1..=7)
        .map(|i| Creator { creator_id: Some(i), name: format!("Creator {i}"), roles: vec!["writer".into()] })
        .collect::<Vec<_>>();
    let mapped = Mapped {
        external_id: "1196188".into(),
        external_url: None,
        site_url: None,
        publisher: None,
        series_id: Some(1),
        series_name: Some("Absolute Superman".into()),
        issue_number: Some("24".into()),
        name: Some("Issue 24".into()),
        description: None,
        image_url: None,
        cover_date: Some("2026-01-01".into()),
        store_date: Some("2026-01-01".into()),
        creators: creators.clone(),
        metadata_status: "complete".into(),
        metron: None,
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
    assert_eq!(wire["creators"][0]["name"], "Creator 1");
    assert_eq!(wire["creators"][6]["creator_id"], 7);
    assert_eq!(wire["metadata_status"], "complete");
}

#[test]
fn render_the_existing_issue_intelligence_shape() {
    let mapped = Mapped {
        external_id: "29319".into(),
        external_url: None,
        site_url: None,
        publisher: Some("DC Comics".into()),
        series_id: Some(1),
        series_name: Some("Hellblazer".into()),
        issue_number: Some("6".into()),
        name: Some("Going For It".into()),
        description: Some("Desc".into()),
        image_url: None,
        cover_date: Some("1988-03-01".into()),
        store_date: Some("1988-03-24".into()),
        creators: vec![Creator { creator_id: Some(1), name: "Jamie Delano".into(), roles: vec!["writer".into()] }],
        metadata_status: "needs_hydration".into(),
        metron: None,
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
        site_url: None,
        publisher: None,
        series_id: Some(4050),
        series_name: Some("Hellblazer".into()),
        issue_number: Some("1".into()),
        name: Some("Going For It".into()),
        description: None,
        image_url: None,
        cover_date: None,
        store_date: None,
        creators: vec![],
        metron: Some(crate::metron_facts::MetronIssueFactsResponse {
            metron_issue_id: 9001,
            price: Some("3.99".into()),
            page_count: Some(32),
            barcode: Some("001234567890".into()),
            variants: vec![9002],
            reprints: vec![9100],
        }),
        metadata_status: "complete".into(),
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
    assert!(READ_SQL.contains("FROM comicvine_issue_entities"));
    assert!(READ_SQL.contains("JOIN comicvine_entities"));
    // Owner isolation: every related projection joins the authenticated user.
    assert!(
        READ_SQL.matches("JOIN me ON me.user_id=t.user_id").count() >= 4,
        "story arcs and character/team/creator discovery must all be owner-scoped"
    );
    // Bounded queries.
    assert!(READ_SQL.contains("LIMIT 10"));
    assert!(READ_SQL.contains("ORDER BY ei.external_id, ei.id LIMIT 60"));
}

#[test]
fn related_discovery_groups_render_wire_shape_with_transparent_reasons() {
    let mapped = Mapped {
        external_id: "100".into(),
        external_url: None,
        site_url: None,
        publisher: None,
        series_id: Some(1),
        series_name: Some("Alpha".into()),
        issue_number: Some("1".into()),
        name: Some("Issue 1".into()),
        description: None,
        image_url: None,
        cover_date: None,
        store_date: None,
        creators: vec![Creator { creator_id: Some(30), name: "Writer One".into(), roles: vec!["writer".into()] }],
        metadata_status: "complete".into(),
        metron: None,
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
        volume_name: Some("Alpha".into()),
        issue_number: Some("2".into()),
        name: Some("Other".into()),
        cover_date: Some("2026-02-01".into()),
        site_url: None,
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
        volume_name: Some("Beta".into()),
        issue_number: Some("3".into()),
        name: Some("Team Up".into()),
        cover_date: None,
        site_url: None,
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
        volume_name: Some("Gamma".into()),
        issue_number: Some("4".into()),
        name: Some("Creator Book".into()),
        cover_date: None,
        site_url: None,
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
    assert_eq!(wire["related_characters"][0]["related_issues"][0]["comicvine_issue_id"], "200");
    assert_eq!(wire["related_characters"][0]["related_issues"][0]["comicpile_matches"][0]["issue_id"], 5);
    assert_eq!(wire["related_teams"][0]["kind"], "team");
    assert_eq!(wire["related_teams"][0]["name"], "Justice League");
    assert_eq!(wire["related_teams"][0]["related_issues"][0]["comicpile_matches"].as_array().unwrap().len(), 0);
    assert_eq!(wire["related_creators"][0]["kind"], "creator");
    assert_eq!(wire["related_creators"][0]["name"], "Writer One");
}

#[test]
fn related_discovery_groups_handle_empty_metadata() {
    let mapped = Mapped {
        external_id: "100".into(),
        external_url: None,
        site_url: None,
        publisher: None,
        series_id: None,
        series_name: None,
        issue_number: None,
        name: None,
        description: None,
        image_url: None,
        cover_date: None,
        store_date: None,
        creators: vec![],
        metadata_status: "not_deep_fetched".into(),
        metron: None,
    };
    let wire = serde_json::to_value(response(mapped, vec![], vec![], vec![], vec![], vec![], vec![], vec![], vec![])).unwrap();
    assert!(wire["related_characters"].as_array().unwrap().is_empty());
}

#[test]
fn parity_issue_intelligence_output_from_typed_projection() {
    // Fixture covers key variants: volume object, publisher as object name,
    // person_credits role merge, story arc/character/team/creator discovery
    // with site urls, and mapped issue fields.
    let mapped = Mapped {
        external_id: "29319".into(),
        external_url: Some("https://comicvine.example/issue/29319".into()),
        site_url: Some("https://comicvine.example/issue/29319-site".into()),
        publisher: Some("DC Comics".into()),
        series_id: Some(4050),
        series_name: Some("Hellblazer".into()),
        issue_number: Some("6".into()),
        name: Some("Going For It".into()),
        description: Some("<p>John faces <b>danger</b>.</p>".into()),
        image_url: Some("https://img.example/cover.jpg".into()),
        cover_date: Some("1988-03-01".into()),
        store_date: Some("1988-03-24".into()),
        creators: vec![
            Creator { creator_id: Some(1), name: "Jamie Delano".into(), roles: vec!["writer".into()] },
            Creator { creator_id: Some(2), name: "John Ridgway".into(), roles: vec!["artist".into(), "cover".into()] },
        ],
        metadata_status: "complete".into(),
        metron: None,
    };
    let arcs = vec![ArcReference { id: 77, reference: json!({"id":77,"name":"Arc One","site_detail_url":"https://comicvine.example/arc/77"}), total: 1 }];
    let related = vec![Related {
        arc_id: 77,
        external_id: "500".into(),
        external_url: None,
        volume_name: Some("Hellblazer".into()),
        issue_number: Some("7".into()),
        name: Some("Next".into()),
        cover_date: Some("1988-04-01".into()),
        site_url: Some("https://comicvine.example/issue/500".into()),
        comicpile_matches: vec![],
    }];
    let wire = serde_json::to_value(response(mapped, arcs, related, vec![], vec![], vec![], vec![], vec![], vec![])).unwrap();

    let expected = json!({
        "comicvine_issue_id":"29319",
        "comicvine_url":"https://comicvine.example/issue/29319",
        "series_name":"Hellblazer",
        "series_id":4050,
        "publisher":"DC Comics",
        "issue_number":"6",
        "name":"Going For It",
        "description":"John faces danger.",
        "image_url":"https://img.example/cover.jpg",
        "cover_date":"1988-03-01",
        "store_date":"1988-03-24",
        "creators":[
            {"creator_id":1,"name":"Jamie Delano","roles":["writer"]},
            {"creator_id":2,"name":"John Ridgway","roles":["artist","cover"]}
        ],
        "story_arcs":[{
            "comicvine_arc_id":77,
            "name":"Arc One",
            "comicvine_url":"https://comicvine.example/arc/77",
            "related_issues":[{
                "comicvine_issue_id":"500",
                "series_name":"Hellblazer",
                "issue_number":"7",
                "name":"Next",
                "cover_date":"1988-04-01",
                "comicvine_url":"https://comicvine.example/issue/500",
                "comicpile_matches":[]
            }],
            "total_related_count":null
        }],
        "related_characters":[],
        "related_teams":[],
        "related_creators":[],
        "metadata_status":"complete",
        "refresh_retry_after_seconds":null
    });
    assert_eq!(wire, expected);
}
