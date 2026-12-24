//! Discovery ranking for a search with `issue_id` (#6348, #7920).

use super::comicvine_v2_support::{set_key, setup_user};
use super::*;

/// `issue_id` turns the plain provider search into explainable discovery:
/// the owned issue's confirmed sibling volume ranks first, carries evidence,
/// and the response explains the ranking. Without `issue_id` the frozen wire
/// contract is unchanged.
#[tokio::test]
async fn search_series_with_issue_id_ranks_and_explains_discovery() {
    let (state, token, csrf, user_id, _guard) = setup_user("cvv2-discovery").await;
    set_key(true);
    let conn = state.pool.get().await.unwrap();
    let t = thread(&conn, user_id, "My X-Men reading run").await;
    let i = issue(&conn, t, "1", 1).await;
    // An earlier confirmed mapping with a non-numeric id keeps only its archive
    // JSON: the import gives it no typed volume row, so its publisher and start
    // year must not win over the typed row of the mapping below (#7920).
    let archive_only: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', 'archive-7920', $1, NOW(), \
             NOW()) RETURNING id",
            &[&json!({"publisher": {"name": "Image"}, "start_year": 2012})],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &archive_only],
    )
    .await
    .unwrap();
    let metadata = json!({
        "publisher": {"name": "Marvel"},
        "start_year": 1981,
        "aliases": "Uncanny X-Men\nX-Men",
    });
    let series_identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider, entity_type, external_id, metadata_json, \
             created_at, updated_at) VALUES ('comicvine', 'series', '777', $1, NOW(), NOW()) \
             RETURNING id",
            &[&metadata],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO thread_external_series_mappings (thread_id, external_identity_id, status, \
         confidence, created_at, updated_at) VALUES ($1, $2, 'confirmed', 1.0, NOW(), NOW())",
        &[&t, &series_identity],
    )
    .await
    .unwrap();

    // A CBL source volume the literal title search does not return must still
    // be discovered from the owned issue's series entry (#6348).
    seed_cbl_source_volume(
        &conn,
        "My X-Men reading run",
        999,
        "X-Men: Legacy",
        "Marvel",
        1981,
    )
    .await;

    let provider_rows = json!({"number_of_total_results": 2, "results": [
        {"id": 888, "name": "Completely Different", "publisher": {"name": "Image"}, "start_year": "2012"},
        {"id": 777, "name": "Uncanny X-Men", "publisher": {"name": "Marvel"}, "start_year": "1981"}
    ]});
    provider_ok(&state, provider_rows.clone());
    let (status, body) = send(
        &state,
        get(
            &format!("/api/v2/comicvine/search/series?q=my+x-men+reading+run&issue_id={i}"),
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["results"][0]["comicvine_volume_id"], 777);
    assert_eq!(body["results"][0]["rank"], 1);
    assert!(body["results"][0]["match_score"].is_number());
    let evidence = body["results"][0]["evidence"].as_array().unwrap();
    assert!(
        evidence.iter().any(|token| token
            .as_str()
            .unwrap()
            .contains("confirmed sibling issue is in this volume")),
        "{evidence:?}"
    );
    // Publisher and start year come from the typed volume row (#7920).
    for expected in ["publisher matches: Marvel", "start year matches: 1981"] {
        assert!(
            evidence
                .iter()
                .any(|token| token.as_str() == Some(expected)),
            "{expected}: {evidence:?}"
        );
    }
    assert_eq!(body["discovery"]["issue_id"], i);
    assert_eq!(body["discovery"]["series_name"], "My X-Men reading run");
    assert_eq!(body["discovery"]["ranked"], true);
    let source_result = body["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|result| result["comicvine_volume_id"] == 999)
        .expect("CBL source volume is injected into the ranked list");
    assert!(
        source_result["evidence"]
            .as_array()
            .unwrap()
            .iter()
            .any(|token| token.as_str().unwrap().contains("CBL/source volume")),
        "{source_result:?}"
    );
    // A ranked response is one complete page so appended pages cannot put a
    // stronger later candidate below a weaker earlier one.
    assert_eq!(body["has_more"], false);
    assert!(body["next_offset"].is_null());
    let search_call = fake(&state)
        .calls()
        .into_iter()
        .find(|call| call.path.contains("resources=volume"))
        .expect("ranked search asked the provider");
    assert!(
        search_call.path.contains("limit=50") && search_call.path.contains("page=1"),
        "{}",
        search_call.path
    );

    // The plain search keeps the provider order and omits discovery entirely.
    provider_ok(&state, provider_rows);
    let (status, body) = send(
        &state,
        get(
            "/api/v2/comicvine/search/series?q=my+x-men+reading+run",
            &token,
            &csrf,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body:?}");
    assert_eq!(body["results"][0]["comicvine_volume_id"], 888);
    assert!(body.get("discovery").is_none(), "{body:?}");
    assert!(body["results"][0].get("rank").is_none(), "{body:?}");
    clear_test_volume_roster("999");
}
