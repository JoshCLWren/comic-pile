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
    // The mapped issue identity comes from the confirmed mapping; the canonical
    // publisher comes from the owned thread's confirmed series identity only
    // when that series is the exact issue's provider volume. There is still no
    // per-related-issue scan in the default (no-related) read.
    assert_eq!(CORE_READ_SQL.matches("JOIN external_identities").count(), 1);
    assert!(CORE_READ_SQL.contains("thread_external_series_mappings"));
    // The thread series lookup only applies to the exact issue's provider
    // volume: volume-level publisher_name comes from the typed
    // comicvine_volumes row, matched on the issue's typed volume_comicvine_id.
    assert!(CORE_READ_SQL.contains("cvv2.comicvine_id = cv.volume_comicvine_id"));
    assert!(CORE_READ_SQL.contains("cvv2.publisher_name"));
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
    // The mapped payload is sourced from the typed tables filled at import.
    assert!(CORE_READ_SQL.contains("LEFT JOIN comicvine_issues cv"));
    assert!(CORE_READ_SQL.contains("LEFT JOIN comicvine_volumes cvv"));
    assert!(!CORE_READ_SQL.contains("LATERAL"));
    assert!(!CORE_READ_SQL.contains("count(DISTINCT"));
    // Related discovery is set-based on the typed comicvine_issue_entities
    // index (no per-issue LATERAL scans over the archive).
    assert!(READ_SQL.contains("JOIN comicvine_issue_entities ie"));
    assert!(!READ_SQL.contains("JOIN LATERAL"));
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
    // Bounded queries: each entity-ref group is capped at 10 and each related
    // issue scan at 60, sourced from the typed comicvine_issue_entities index.
    assert_eq!(READ_SQL.matches("LIMIT 10").count(), 4);
    assert_eq!(READ_SQL.matches("LIMIT 60").count(), 4);
    assert!(READ_SQL.contains("ORDER BY ie.comicvine_id"));
}

#[test]
fn related_discovery_groups_render_wire_shape_with_transparent_reasons() {
    let mapped = Mapped {
        external_id: "100".into(),
        external_url: None,
        publisher: None,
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

fn metadata_variants() -> Vec<Value> {
    // A complete raw provider payload (deep fetch) shared by the in-sync
    // variants, so the freshness logic sees a healthy deep fetch.
    let complete_raw = |name: &str, number: &str| {
        json!({
            "id": 9000, "name": name, "issue_number": number,
            "cover_date": "2026-01-15", "store_date": "2026-01-16",
            "image": {"original_url": "https://example.test/raw.jpg"},
            "volume": {"id": 40, "name": "Volume 40"},
            "person_credits": [{"id": 11, "name": "Writer A", "role": "writer"}],
            "character_credits": [], "team_credits": [],
            "story_arc_credits": [],
            "date_last_updated": "2026-01-15T00:00:00+00:00"
        })
    };
    // Every top-level field is present, so the typed-column normalization
    // (COALESCE with the raw payload as fallback) resolves to the same value
    // the JSON read saw directly. This exercises: modern volume object vs
    // legacy volume_id/volume_name, top-level image_url vs primary_image,
    // person_credits vs creator_credits, present vs absent credits, and a
    // stale raw payload that forces needs_hydration.
    vec![
        json!({
            "name": "Alpha One", "issue_number": "7",
            "cover_date": "2026-01-15", "store_date": "2026-01-16",
            "description": "The <b>first</b> issue.",
            "volume": {"id": 40, "name": "Volume 40"},
            "image_url": "https://example.test/cover.jpg",
            "site_detail_url": "https://comicvine.example/alpha/1",
            "publisher": {"name": "Alpha Pub"},
            "person_credits": [{"id": 11, "name": "Writer A", "role": "writer"}],
            "raw_provider_payload": complete_raw("Alpha One", "7"),
            "deep_metadata_refreshed_at": "2026-12-24T00:00:00+00:00"
        }),
        json!({
            "name": "Beta Two", "issue_number": "2",
            "cover_date": "2025-05-01", "store_date": "2025-05-02",
            "description": "Beta issue.",
            "volume_id": 41, "volume_name": "Volume 41",
            "image_url": "https://example.test/beta.jpg",
            "primary_image": "https://example.test/beta-primary.jpg",
            "creator_credits": [{"id": 22, "name": "Artist B", "role": "penciller"}],
            "raw_provider_payload": complete_raw("Beta Two", "2"),
            "deep_metadata_refreshed_at": "2026-12-24T00:00:00+00:00"
        }),
        // A complete deep fetch with no credits: metadata_status reports the
        // no-credits state instead of "complete".
        json!({
            "name": "Delta Four", "issue_number": "4",
            "cover_date": "2024-11-01", "store_date": "2024-11-02",
            "description": "Delta issue.",
            "volume": {"id": 43, "name": "Volume 43"},
            "image_url": "https://example.test/delta.jpg",
            "person_credits": [],
            "raw_provider_payload": complete_raw("Delta Four", "4"),
            "deep_metadata_refreshed_at": "2026-12-24T00:00:00+00:00"
        }),
        // An incomplete raw provider payload (missing date_last_updated) marks
        // the read stale regardless of the top-level fields.
        json!({
            "name": "Echo Five", "issue_number": "6",
            "cover_date": "2023-07-01", "store_date": "2023-07-02",
            "description": "Echo issue.",
            "volume": {"id": 44, "name": "Volume 44"},
            "image_url": "https://example.test/echo.jpg",
            "person_credits": [{"id": 55, "name": "Writer E", "role": "writer"}],
            "raw_provider_payload": {
                "id": 9000, "name": "Echo Five", "issue_number": "6",
                "cover_date": "2023-07-01", "store_date": "2023-07-02",
                "image": {"original_url": "https://example.test/raw.jpg"},
                "volume": {"id": 44, "name": "Volume 44"},
                "person_credits": [{"id": 55, "name": "Writer E", "role": "writer"}],
                "character_credits": [], "team_credits": [],
                "story_arc_credits": []
            },
            "deep_metadata_refreshed_at": "2026-12-24T00:00:00+00:00"
        }),
    ]
}

/// What the JSON-version read produced for the mapped issue, computed from the
/// raw provider payload with the same extraction functions `response()` uses.
fn expected_intelligence_fields(raw: &Value, needs_repair: bool) -> Value {
    let mapped = Mapped {
        external_id: "x".into(),
        external_url: None,
        publisher: None,
        metadata: raw.clone(),
        needs_repair,
    };
    let (series_id, series_name) = series(&raw);
    let (metadata_status, _) = status(&mapped);
    json!({
        "series_id": series_id,
        "series_name": series_name,
        "issue_number": as_string(&raw["issue_number"]),
        "name": as_string(&raw["name"]),
        "description": plain_text(&raw["description"]),
        "image_url": image(&raw),
        "cover_date": as_string(&raw["cover_date"]),
        "store_date": as_string(&raw["store_date"]),
        "creators": creators(&raw),
        "metadata_status": metadata_status,
    })
}

#[tokio::test]
async fn typed_intelligence_matches_json_output_for_every_metadata_variant() {
    let url = std::env::var("RUST_ROLL_TEST_DATABASE_URL")
        .expect("RUST_ROLL_TEST_DATABASE_URL is required for database-backed tests");
    let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
        .await
        .expect("disposable PostgreSQL");
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let username = "parity-reader";
    let jti = "parity-jti";
    let epoch = i64::MAX;

    client
        .execute(
            "TRUNCATE users, threads, issues, external_identities, \
             issue_external_identity_mappings, comicvine_issues, \
             comicvine_volumes, comicvine_issue_entities, comicvine_entities \
             CASCADE",
            &[],
        )
        .await
        .expect("truncate parity tables");

    client
        .execute("INSERT INTO users (id, username) VALUES (1, $1)", &[&username])
        .await
        .expect("seed parity reader");

    for (index, raw) in metadata_variants().iter().enumerate() {
        let issue_id = (1000 + index) as i32;
        let thread_id = (100 + index) as i32;
        let identity_id = (2000 + index) as i32;
        let series_identity_id = (3000 + index) as i32;
        // The issue's provider volume id, as stored on the typed volume row.
        let volume_id: i64 = raw["volume"]
            .as_i64()
            .or_else(|| raw["volume_id"].as_i64())
            .expect("variant volume id");
        let external_id = format!("9{index:04}");

        client
            .execute(
                "INSERT INTO threads (id, user_id, title, status, issues_remaining, \
                 total_issues, queue_position) VALUES ($1, 1, $2, 'active', 1, 1, 1)",
                &[&thread_id, &format!("Thread {index}")],
            )
            .await
            .expect("seed parity thread");
        client
            .execute(
                "INSERT INTO issues (id, thread_id, issue_number, status, position, \
                 created_at) VALUES ($1, $2, $3, 'unread', 1, NOW())",
                &[&issue_id, &thread_id, &"3"],
            )
            .await
            .expect("seed parity issue");
        // Inserting the issue identity runs the normalize trigger, which fills
        // comicvine_issues (and comicvine_issue_entities) from this metadata.
        client
            .execute(
                "INSERT INTO external_identities \
                 (id, provider, entity_type, external_id, metadata_json, \
                  created_at, updated_at, provider_updated_at) \
                 VALUES ($1, 'comicvine', 'issue', $2, $3, NOW(), NOW(), NULL)",
                &[&identity_id, &external_id, raw],
            )
            .await
            .expect("seed parity identity");
        client
            .execute(
                "INSERT INTO issue_external_identity_mappings \
                 (issue_id, external_identity_id, status, confidence, evidence_json, \
                  created_at, updated_at) \
                 VALUES ($1, $2, 'confirmed', 0.9, '{}'::json, NOW(), NOW())",
                &[&issue_id, &identity_id],
            )
            .await
            .expect("seed parity mapping");
        // The issue's provider volume is represented by a typed volume row.
        client
            .execute(
                "INSERT INTO external_identities \
                 (id, provider, entity_type, external_id, metadata_json, \
                  created_at, updated_at) \
                 VALUES ($1, 'comicvine', 'series', $2, '{}'::jsonb, NOW(), NOW())",
                &[&series_identity_id, &volume_id.to_string()],
            )
            .await
            .expect("seed parity series identity");
        client
            .execute(
                "UPDATE comicvine_volumes SET name = $1, publisher_name = $2 \
                 WHERE comicvine_id = $3",
                &[&format!("Volume {volume_id}"), &"Parity Publisher", &volume_id],
            )
            .await
            .expect("seed typed volume");

        let row = client
            .query_opt(CORE_READ_SQL, &[&username, &jti, &epoch, &issue_id])
            .await
            .expect("read row")
            .expect("mapped row present");
        let payload: String = row.try_get(0).expect("payload text");
        let snapshot: Snapshot = serde_json::from_str(&payload).expect("snapshot json");
        let mapped = snapshot.mapped.expect("mapped present");
        let needs_repair = mapped.needs_repair;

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

        let expected = expected_intelligence_fields(raw, needs_repair);
        for (field, expected_value) in expected.as_object().expect("expected object") {
            assert_eq!(
                wire[field],
                *expected_value,
                "variant {index} field {field}: raw={raw}"
            );
        }
    }
}
