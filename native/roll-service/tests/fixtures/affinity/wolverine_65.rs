use super::*;
use comicpile_roll_service::affinity::{
    predict_affinity, round_half_step, AffinityConfig, AffinityFeature, AffinityStatus,
    FeatureFamily, RatedIssue, SelectedModel,
};
use comicpile_roll_service::creators_v2::affinity_loading::load_creator_affinity_input;
use serde_json::Map;
use std::collections::{BTreeMap, BTreeSet};

#[derive(serde::Deserialize)]
struct Comic {
    number: String,
    comicvine_id: String,
    rating: Option<f64>,
    rated_at: Option<i64>,
    metadata: Value,
}

// Published #7147 creator-only projection. Exercise the actual scoped
// loader and authorized HTTP endpoint without tags or other namespaces.
#[tokio::test]
async fn wolverine_65_creator_only_matches_published_ratings() {
    let comics: Vec<Comic> =
        serde_json::from_str(include_str!("wolverine_65_creator_only.json")).unwrap();
    assert_eq!(comics.len(), 12);
    for number in ["64", "65"] {
        let metadata = &comics
            .iter()
            .find(|comic| comic.number == number)
            .unwrap()
            .metadata;
        assert_eq!(metadata["creator_credits"], json!([]));
        assert!(!metadata["person_credits"].as_array().unwrap().is_empty());
    }
    let (state, token, csrf, user_id, _guard) = setup_user("affinity-wolverine-65").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Wolverine (1988)").await;
    let mut target = None;
    let mut expected = Vec::new();
    for (index, comic) in comics.into_iter().enumerate() {
        let position = i32::try_from(index + 1).unwrap();
        let status = if comic.rating.is_some() {
            "read"
        } else {
            "unread"
        };
        let issue_id = issue(&conn, thread_id, &comic.number, position, status).await;
        metadata_identity(&conn, issue_id, &comic.comicvine_id, comic.metadata).await;
        if let Some(rating) = comic.rating {
            let timestamp = comic.rated_at.expect("published rating timestamp");
            conn.execute(
                "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
                 VALUES ('rate', to_timestamp($5::bigint::double precision), $1, $2, $3, $4)",
                &[&thread_id, &issue_id, &rating, &user_id, &timestamp],
            )
            .await
            .unwrap();
            expected.push((comic.number, rating));
        } else {
            assert_eq!(comic.number, "65");
            assert!(target.replace(issue_id).is_none());
        }
    }
    let observed: Vec<(String, f64)> = conn
        .query(
            "SELECT i.issue_number, e.rating::double precision
             FROM events e JOIN issues i ON i.id=e.issue_id
             WHERE e.user_id=$1 AND e.thread_id=$2 AND e.type='rate'
             ORDER BY i.position",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(observed, expected);
    assert_eq!(observed.len(), 11);
    drop(conn);

    let (status, body) = get_affinity(&state, &token, &csrf, target.unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["model"], "fallback_equal_namespaces");
    assert_eq!(body["history_rows"], 11);
    assert_eq!(body["matching_evidence_issues"], 11);
    assert_eq!(body["target_feature_count"], 6);
    assert_eq!(body["known_feature_count"], 6);
    let contributions = body["contributions"].as_array().unwrap();
    for (namespace, stable_id) in [
        ("creator:writer", "12272"),
        ("creator:penciler", "3267"),
        ("creator:inker", "3267"),
        ("creator:cover", "3267"),
        ("creator:colorist", "25538"),
        ("creator:editor", "40985"),
    ] {
        assert!(
            contributions
                .iter()
                .any(|credit| credit["namespace"] == namespace && credit["stable_id"] == stable_id),
            "missing {namespace}:{stable_id} in {body:?}"
        );
    }
    approx(body["coverage"].as_f64().unwrap(), 1.0);
    approx(body["personal_mean"].as_f64().unwrap(), 35.0 / 11.0);
    assert!(
        (body["estimate"].as_f64().unwrap() - 3.155725706260466).abs() < 1e-9,
        "{body:?}"
    );
}

fn raw_provider_name(names: &Map<String, Value>, id: i64) -> String {
    names
        .get(&id.to_string())
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("raw fixture missing provider name for {id}"))
        .to_string()
}

fn raw_credit_objects(value: &Value, names: &Map<String, Value>) -> Vec<Value> {
    value
        .as_array()
        .expect("raw creator array")
        .iter()
        .map(|entry| {
            let pair = entry.as_array().expect("raw creator pair");
            let id = pair[0].as_i64().expect("creator provider id");
            let role = pair[1].as_str().expect("creator role");
            json!({"id": id, "name": raw_provider_name(names, id), "role": role})
        })
        .collect()
}

fn raw_semantic_objects(value: &Value, names: &Map<String, Value>) -> Vec<Value> {
    value
        .as_array()
        .expect("raw semantic array")
        .iter()
        .map(|entry| {
            let id = entry.as_i64().expect("semantic provider id");
            json!({"id": id, "name": raw_provider_name(names, id)})
        })
        .collect()
}

// #7174: exercise the real scoped loader from raw metadata (not
// pre-normalized target inputs) and pin the narrow 11-row reference
// predictions, target feature breakdown and target exclusion.
#[tokio::test]
async fn wolverine_65_raw_loader_pins_narrow_reference_predictions() {
    let raw: Value = serde_json::from_str(include_str!("wolverine_65_raw.json")).unwrap();
    let names = raw["names"].as_object().expect("raw names dictionary");
    let rows = raw["rows"].as_array().expect("raw rows array");
    assert_eq!(rows.len(), 12);
    let (state, token, csrf, user_id, _guard) = setup_user("wol65-raw").await;
    let conn = state.pool.get().await.unwrap();
    let thread_id = thread(&conn, user_id, "Wolverine (1988)").await;
    let mut tag_defs: BTreeMap<i64, (String, String)> = BTreeMap::new();
    let mut assignments: BTreeSet<(i64, String, i32)> = BTreeSet::new();
    let mut target = None;
    let mut rated_count = 0usize;
    let mut rating_sum = 0.0;
    for (index, row) in rows.iter().enumerate() {
        let columns = row.as_array().expect("raw row");
        assert_eq!(columns.len(), 14, "raw row column count");
        let number = columns[1].as_str().expect("issue number");
        let comicvine_id = columns[2].as_str().expect("comicvine id");
        let rating = columns[3].as_f64();
        let metadata = json!({
            "creator_credits": raw_credit_objects(&columns[5], names),
            "person_credits": raw_credit_objects(&columns[6], names),
            "characters": raw_semantic_objects(&columns[7], names),
            "character_credits": raw_semantic_objects(&columns[8], names),
            "teams": raw_semantic_objects(&columns[9], names),
            "team_credits": raw_semantic_objects(&columns[10], names),
            "story_arcs": raw_semantic_objects(&columns[11], names),
            "story_arc_credits": raw_semantic_objects(&columns[12], names),
        });
        let status = if rating.is_some() { "read" } else { "unread" };
        let issue_id = issue(
            &conn,
            thread_id,
            number,
            i32::try_from(index + 1).unwrap(),
            status,
        )
        .await;
        metadata_identity(&conn, issue_id, comicvine_id, metadata).await;
        if let Some(rating) = rating {
            let timestamp: i64 = columns[4]
                .as_str()
                .expect("raw rating timestamp")
                .parse()
                .expect("epoch seconds");
            conn.execute(
                "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
                 VALUES ('rate', to_timestamp($5::bigint::double precision), $1, $2, $3, $4)",
                &[&thread_id, &issue_id, &rating, &user_id, &timestamp],
            )
            .await
            .unwrap();
            rated_count += 1;
            rating_sum += rating;
        } else {
            assert_eq!(number, "65");
            assert!(target.replace(issue_id).is_none());
        }
        for tag in columns[13].as_array().expect("raw tags array") {
            let tuple = tag.as_array().expect("raw tag tuple");
            let target_type = tuple[0].as_str().expect("tag target type");
            let tag_id = tuple[1].as_i64().expect("tag id");
            let normalized = tuple[2].as_str().expect("tag normalized name");
            // The raw projection coalesces distinct tags sharing one name;
            // keep both tag IDs by scoping the second physical tag private.
            let scope = if tag_id == 10_000_003 {
                "private"
            } else {
                "global"
            };
            tag_defs
                .entry(tag_id)
                .or_insert_with(|| (normalized.to_string(), scope.to_string()));
            let assignment_target = if target_type == "Thread" {
                thread_id
            } else {
                assert_eq!(target_type, "Issue");
                issue_id
            };
            assignments.insert((tag_id, target_type.to_string(), assignment_target));
        }
    }
    assert_eq!(rated_count, 11);
    assert!((rating_sum - 35.0).abs() < 1e-9);
    let target_id = target.expect("raw fixture target issue");
    for (tag_id, (normalized, scope)) in &tag_defs {
        let tag_id = i32::try_from(*tag_id).unwrap();
        let owner = (scope.as_str() == "private").then_some(user_id);
        conn.execute(
            "INSERT INTO tags (id, name, normalized_name, scope, owner_user_id, color, created_at, updated_at)
             VALUES ($1, $2, $2, $3, $4, '#225588', NOW(), NOW())",
            &[&tag_id, &normalized.as_str(), &scope.as_str(), &owner],
        )
        .await
        .unwrap();
    }
    for (tag_id, target_type, assignment_target) in &assignments {
        let tag_id = i32::try_from(*tag_id).unwrap();
        conn.execute(
            "INSERT INTO tag_assignments_arc (tag_id, created_at, issue_id, thread_id, custom_cbl_list_id)
             VALUES ($1, NOW(),
               CASE WHEN $2 = 'Issue' THEN $3::int4 END,
               CASE WHEN $2 = 'Thread' THEN $3::int4 END,
               CASE WHEN $2 = 'ReadingList' THEN $3::int4 END)",
            &[&tag_id, &target_type.as_str(), assignment_target],
        )
        .await
        .unwrap();
    }
    let observed: Vec<(String, f64)> = conn
        .query(
            "SELECT i.issue_number, e.rating::double precision
             FROM events e JOIN issues i ON i.id=e.issue_id
             WHERE e.user_id=$1 AND e.thread_id=$2 AND e.type='rate'
             ORDER BY i.position",
            &[&user_id, &thread_id],
        )
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect();
    assert_eq!(
        observed
            .iter()
            .map(|(_, rating)| *rating)
            .collect::<Vec<_>>(),
        vec![2.0, 3.0, 3.5, 3.0, 4.0, 3.0, 4.0, 3.5, 3.5, 3.0, 2.5]
    );
    assert_eq!(
        observed
            .iter()
            .filter(|(number, _)| number.as_str() == "64")
            .map(|(_, rating)| *rating)
            .collect::<Vec<_>>(),
        vec![2.5]
    );
    let target_ratings: i64 = conn
        .query_one(
            "SELECT count(*)::bigint FROM events
             WHERE issue_id=$1 AND type='rate' AND rating IS NOT NULL",
            &[&target_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(target_ratings, 0, "target #65 has no saved rating");
    drop(conn);

    let input = load_creator_affinity_input(&state, user_id, i64::from(target_id))
        .await
        .unwrap();
    assert!(input.target_owned);
    assert_eq!(input.target_issue_id, target_id.to_string());
    assert_eq!(input.history.len(), 11);
    assert_eq!(
        input
            .target_features
            .iter()
            .filter(|feature| feature.namespace.starts_with("creator:"))
            .count(),
        6
    );
    assert_eq!(
        input
            .target_features
            .iter()
            .filter(|feature| feature.namespace == "character")
            .count(),
        9
    );
    assert_eq!(
        input
            .target_features
            .iter()
            .filter(|feature| feature.namespace == "team")
            .count(),
        2
    );
    let custom: Vec<_> = input
        .target_features
        .iter()
        .filter(|feature| feature.namespace == "custom")
        .collect();
    assert_eq!(custom.len(), 1);
    assert_eq!(custom[0].display_label, "x-men");
    assert_eq!(custom[0].stable_id, "tag:x-men");
    assert_eq!(input.target_features.len(), 18);
    // The explicit `character:wolverine` tag (3303) and provider character
    // 1440 are one proven identity: one feature with merged provenance, and
    // no separate custom/tag Wolverine entity.
    let wolverine: Vec<_> = input
        .target_features
        .iter()
        .filter(|feature| feature.display_label.eq_ignore_ascii_case("wolverine"))
        .collect();
    assert_eq!(wolverine.len(), 1, "one Wolverine identity");
    assert_eq!(wolverine[0].namespace, "character");
    assert_eq!(wolverine[0].stable_id, "1440");
    assert!(wolverine[0].source.contains("tag:3303"));
    assert!(wolverine[0].origin.is_provider() && wolverine[0].origin.is_tag());
    assert!(!input.target_features.iter().any(|feature| {
        feature.namespace == "custom" && feature.display_label.eq_ignore_ascii_case("wolverine")
    }));

    let config = AffinityConfig::default();
    let combined = input.predict(config.clone());
    assert_eq!(combined.status, AffinityStatus::Ready, "{combined:?}");
    assert_eq!(
        combined.selected_model,
        SelectedModel::FallbackEqualNamespaces
    );
    assert_eq!(combined.selected_family, FeatureFamily::Combined);
    assert_eq!(combined.history_rows, 11);
    assert_eq!(combined.ignored_rows, 0);
    assert_eq!(combined.matching_evidence_issues, 11);
    assert_eq!(combined.target_feature_count, 18);
    assert_eq!(combined.known_feature_count, 17);
    approx(combined.coverage, 17.0 / 18.0);
    let combined_estimate = combined.estimate.expect("combined estimate");
    assert!(
        (combined_estimate - 3.1412795111157417).abs() < 1e-9,
        "combined estimate {combined_estimate}"
    );
    assert!(
        (combined_estimate - 3.5).abs() > 1e-6,
        "not the default fallback"
    );
    assert_eq!(round_half_step(combined_estimate), 3.0);
    assert_eq!(combined.contributions.len(), 17);
    assert!(combined
        .contributions
        .iter()
        .any(|feature| feature.namespace == "team" && feature.stable_id == "3775"));
    assert!(combined
        .contributions
        .iter()
        .any(|feature| feature.namespace == "custom" && feature.display_label == "x-men"));
    let mut pools: BTreeMap<&str, f64> = BTreeMap::new();
    for feature in &combined.contributions {
        *pools.entry(feature.namespace.as_str()).or_default() += feature.contribution;
    }
    approx(pools["character"], -0.013406385281385243);
    approx(pools["team"], -0.0010398098633391702);

    // Creator-only narrow candidate over the same loader output.
    let creator_history: Vec<RatedIssue> = input
        .history
        .iter()
        .map(|row| {
            let mut projected = row.clone();
            projected
                .features
                .retain(|feature| feature.namespace.starts_with("creator:"));
            projected
        })
        .collect();
    let creator_target: Vec<AffinityFeature> = input
        .target_features
        .iter()
        .filter(|feature| feature.namespace.starts_with("creator:"))
        .cloned()
        .collect();
    let creator_only = predict_affinity(
        &creator_history,
        &input.target_issue_id,
        &creator_target,
        config.clone(),
    );
    assert_eq!(
        creator_only.status,
        AffinityStatus::Ready,
        "{creator_only:?}"
    );
    assert_eq!(
        creator_only.selected_model,
        SelectedModel::FallbackEqualNamespaces
    );
    assert_eq!(creator_only.history_rows, 11);
    assert_eq!(creator_only.matching_evidence_issues, 11);
    assert_eq!(creator_only.target_feature_count, 6);
    assert_eq!(creator_only.known_feature_count, 6);
    let creator_estimate = creator_only.estimate.expect("creator estimate");
    assert!(
        (creator_estimate - 3.155725706260466).abs() < 1e-9,
        "creator estimate {creator_estimate}"
    );
    assert!(
        (creator_estimate - 3.5).abs() > 1e-6,
        "not the default fallback"
    );
    assert_eq!(round_half_step(creator_estimate), 3.0);

    let (status, body) = get_affinity(&state, &token, &csrf, target_id).await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["status"], "ready");
    assert_eq!(body["model"], "fallback_equal_namespaces");
    assert_eq!(body["history_rows"], 11);
    assert_eq!(body["matching_evidence_issues"], 11);
    assert_eq!(body["target_feature_count"], 18);
    assert_eq!(body["known_feature_count"], 17);
    approx(body["coverage"].as_f64().unwrap(), 17.0 / 18.0);
    let http_estimate = body["estimate"].as_f64().unwrap();
    assert!(
        (http_estimate - 3.1412795111157417).abs() < 1e-9,
        "{body:?}"
    );
    assert_eq!(round_half_step(http_estimate), 3.0);
    assert_eq!(body["backtest"]["status"], "insufficient_history");
    assert_eq!(body["backtest"]["usable_rows"], 11);

    // A synthetic target rating in this disposable test must still be
    // excluded: prediction and evidence stay unchanged.
    let conn = state.pool.get().await.unwrap();
    conn.execute(
        "INSERT INTO events (type, timestamp, thread_id, issue_id, rating, user_id)
         VALUES ('rate', NOW(), $1, $2, $3, $4)",
        &[&thread_id, &target_id, &5.0, &user_id],
    )
    .await
    .unwrap();
    drop(conn);
    let (after_status, after) = get_affinity(&state, &token, &csrf, target_id).await;
    assert_eq!(after_status, StatusCode::OK, "{after:?}");
    assert_eq!(after["status"], body["status"]);
    assert_eq!(after["estimate"], body["estimate"]);
    assert_eq!(after["history_rows"], body["history_rows"]);
    assert_eq!(
        after["matching_evidence_issues"],
        body["matching_evidence_issues"]
    );
    assert_eq!(after["known_feature_count"], body["known_feature_count"]);
    assert_eq!(after["contributions"], body["contributions"]);
}
