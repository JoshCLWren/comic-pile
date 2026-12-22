use super::{database_fixture, set_writer_token, valid_payload, writer_headers};
use crate::db;
use crate::releases::provenance::parse_provenance;
use crate::releases::{publish, reconcile, SourceQuery};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde_json::json;

#[test]
fn provenance_parser_keeps_shape_and_rejects_unknown_keys() {
    let typed = parse_provenance(&json!({
        "classification": "internal",
        "reader_reachable": false,
        "inspected_issue_numbers": [3, 1],
        "scope_fences": [],
        "contradicting_evidence": null,
        "source_date": "2026-12-20",
        "source_order": 7,
        "linked_issue": 7645
    }))
    .expect("known shape parses");
    assert_eq!(
        typed
            .present_keys()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "classification",
            "contradicting_evidence",
            "inspected_issue_numbers",
            "linked_issue",
            "reader_reachable",
            "scope_fences",
            "source_date",
            "source_order"
        ]
    );
    assert_eq!(
        typed.null_keys().to_vec(),
        vec!["contradicting_evidence".to_string()]
    );
    assert_eq!(typed.inspected_issue_numbers().to_vec(), vec![3_i64, 1]);
    assert_eq!(typed.source_date(), Some("2026-12-20"));

    let unknown = parse_provenance(&json!({"surprise": true})).unwrap_err();
    assert_eq!(unknown.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unknown.detail().contains("unsupported provenance field"));

    let bad_date = parse_provenance(&json!({"source_date": "not-a-date"})).unwrap_err();
    assert!(bad_date.detail().contains("source_date"));
}

#[tokio::test]
async fn publish_writes_and_reads_typed_provenance() {
    let (state, _guard) = database_fixture().await;
    set_writer_token(Some("writer-secret"));
    let merge_sha = "d".repeat(40);
    let mut payload = valid_payload(1501, &merge_sha);
    payload.visibility = "internal".to_string();
    payload.provenance_json = json!({
        "classification": "internal",
        "classification_reason": "Typed provenance round-trip.",
        "reason": "normalization",
        "reader_reachable": false,
        "reader_reachable_path": null,
        "user_visible_evidence": "",
        "readers_benefit": "Faster provenance reads.",
        "source": "github",
        "source_path": "native/roll-service/src/releases.rs",
        "source_date": "2026-12-20",
        "source_checksum": "abc123",
        "source_order": 7,
        "importer_version": "release-writer/2",
        "raw_source": "merged PR #7645",
        "source_pr_number": 1501,
        "source_merge_sha": merge_sha,
        "linked_issue": 7645,
        "inspected_issue_numbers": [7645, 7590],
        "scope_fences": ["database"],
        "contradicting_evidence": [],
        "linked_issues": [7590, 7592],
        "closes": [7645],
        "changed_files": ["native/migrate/migrations/release.sql"],
        "internal_engineering_terms": ["provenance"]
    });
    let expected = payload.provenance_json.clone();

    let Json(created) = publish(
        State(state.clone()),
        writer_headers(),
        Json(payload.clone()),
    )
    .await
    .expect("publish writes typed provenance");
    assert_eq!(created.provenance_json, expected);

    let connection = db::checkout(&state).await.expect("fixture connection");
    // The legacy column still exists in this step, but the writer must not use
    // it: the release saved above and the column keeps its placeholder default.
    let legacy: String = connection
        .query_one(
            "SELECT provenance_json::text FROM releases WHERE id = $1",
            &[&created.id],
        )
        .await
        .expect("legacy column still exists")
        .get(0);
    assert_eq!(legacy, "{}", "writer leaves the legacy column alone");
    let counts = connection
        .query_one(
            "SELECT \
                 (SELECT count(*) FROM release_provenance WHERE release_id = $1) AS provenance, \
                 (SELECT count(*) FROM release_inspected_issue_numbers WHERE release_id = $1) AS inspected, \
                 (SELECT count(*) FROM release_scope_fences WHERE release_id = $1) AS fences, \
                 (SELECT count(*) FROM release_contradicting_evidence WHERE release_id = $1) AS contradicting, \
                 (SELECT count(*) FROM release_linked_issues WHERE release_id = $1 AND relation = 'linked') AS linked, \
                 (SELECT count(*) FROM release_linked_issues WHERE release_id = $1 AND relation = 'closes') AS closes, \
                 (SELECT count(*) FROM release_changed_files WHERE release_id = $1) AS files, \
                 (SELECT count(*) FROM release_internal_terms WHERE release_id = $1) AS terms, \
                 (SELECT present_keys FROM release_provenance WHERE release_id = $1) AS keys, \
                 (SELECT null_keys FROM release_provenance WHERE release_id = $1) AS nulls",
            &[&created.id],
        )
        .await
        .expect("typed rows");
    assert_eq!(counts.get::<_, i64>("provenance"), 1);
    assert_eq!(counts.get::<_, i64>("inspected"), 2);
    assert_eq!(counts.get::<_, i64>("fences"), 1);
    assert_eq!(counts.get::<_, i64>("contradicting"), 0);
    assert_eq!(counts.get::<_, i64>("linked"), 2);
    assert_eq!(counts.get::<_, i64>("closes"), 1);
    assert_eq!(counts.get::<_, i64>("files"), 1);
    assert_eq!(counts.get::<_, i64>("terms"), 1);
    let keys: Vec<String> = counts.get("keys");
    let nulls: Vec<String> = counts.get("nulls");
    assert!(keys.iter().any(|key| key == "contradicting_evidence"));
    assert!(keys.iter().any(|key| key == "reader_reachable_path"));
    assert_eq!(nulls, vec!["reader_reachable_path".to_string()]);

    // Reads come from the typed tables, not from the JSON column. Change only
    // the typed row: a read that consulted the JSON column would miss it. (A
    // JSON write would not prove this, because the projection trigger copies
    // every JSON write into the typed tables.)
    connection
        .execute(
            "UPDATE release_provenance SET classification = 'public' WHERE release_id = $1",
            &[&created.id],
        )
        .await
        .expect("mutate typed row only");
    drop(connection);
    let mut typed_expected = expected.clone();
    typed_expected["classification"] = json!("public");

    let Json(reconciled) = reconcile(
        State(state.clone()),
        writer_headers(),
        Query(SourceQuery {
            source_repository: Some("JoshCLWren/comic-pile".to_string()),
            source_pr_number: Some("1501".to_string()),
            source_merge_sha: None,
        }),
    )
    .await
    .expect("source reconciles from typed tables");
    assert_eq!(
        reconciled.release.expect("release").provenance_json,
        typed_expected
    );

    // The production release writer inserts and updates releases with raw
    // SQL and sets only provenance_json. The trigger keeps the typed tables,
    // and so the API read, in step with that writer.
    let outside_write = json!({
        "classification": "public",
        "reason": "outside writer",
        "closes": [7672]
    });
    let connection = db::checkout(&state).await.expect("fixture connection");
    connection
        .execute(
            "UPDATE releases SET provenance_json = $1::text::json WHERE id = $2",
            &[&outside_write.to_string(), &created.id],
        )
        .await
        .expect("raw JSON write");
    drop(connection);
    let Json(projected) = reconcile(
        State(state.clone()),
        writer_headers(),
        Query(SourceQuery {
            source_repository: Some("JoshCLWren/comic-pile".to_string()),
            source_pr_number: Some("1501".to_string()),
            source_merge_sha: None,
        }),
    )
    .await
    .expect("source reconciles after a raw JSON write");
    assert_eq!(
        projected.release.expect("release").provenance_json,
        outside_write
    );

    // Replacing a provenance object must replace its positional child sets,
    // including arrays that became empty or absent. Retain ordering and duplicates.
    payload.provenance_json = json!({
        "classification": "internal",
        "inspected_issue_numbers": [9, 4, 9],
        "scope_fences": [],
        "linked_issues": [],
        "closes": [7645, 7590],
        "changed_files": ["native/roll-service/src/releases.rs"]
    });
    let replacement = payload.provenance_json.clone();
    let Json(updated) = publish(State(state.clone()), writer_headers(), Json(payload))
        .await
        .expect("publish replaces old positional child sets");
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.provenance_json, replacement);

    let connection = db::checkout(&state).await.expect("fixture connection");
    let remaining = connection
        .query_one(
            "SELECT \
                 (SELECT count(*) FROM release_scope_fences WHERE release_id = $1), \
                 (SELECT count(*) FROM release_linked_issues WHERE release_id = $1 AND relation = 'linked'), \
                 (SELECT count(*) FROM release_internal_terms WHERE release_id = $1), \
                 (SELECT count(*) FROM release_changed_files WHERE release_id = $1)",
            &[&created.id],
        )
        .await
        .expect("replacement child counts");
    assert_eq!(remaining.get::<_, i64>(0), 0);
    assert_eq!(remaining.get::<_, i64>(1), 0);
    assert_eq!(remaining.get::<_, i64>(2), 0);
    assert_eq!(remaining.get::<_, i64>(3), 1);

    set_writer_token(None);
}

#[tokio::test]
async fn concurrent_publish_keeps_one_typed_provenance_set() {
    let (state, _guard) = database_fixture().await;
    set_writer_token(Some("writer-secret"));
    let payload = valid_payload(1502, &"e".repeat(40));
    let first = publish(
        State(state.clone()),
        writer_headers(),
        Json(payload.clone()),
    );
    let second = publish(State(state.clone()), writer_headers(), Json(payload));
    let (first, second) = tokio::join!(first, second);
    let ids: Vec<i32> = [first, second]
        .into_iter()
        .filter_map(Result::ok)
        .map(|Json(release)| release.id)
        .collect();
    assert_eq!(ids.len(), 2, "both concurrent publishes resolve");
    assert!(ids.iter().all(|id| *id == ids[0]), "both resolve one row");

    let connection = db::checkout(&state).await.expect("fixture connection");
    let releases: i64 = connection
        .query_one(
            "SELECT count(*) FROM releases WHERE source_pr_number = 1502",
            &[],
        )
        .await
        .expect("release count")
        .get(0);
    let typed: i64 = connection
        .query_one(
            "SELECT count(*) FROM release_provenance WHERE release_id = $1",
            &[&ids[0]],
        )
        .await
        .expect("typed count")
        .get(0);
    let inspected: i64 = connection
        .query_one(
            "SELECT count(*) FROM release_inspected_issue_numbers WHERE release_id = $1",
            &[&ids[0]],
        )
        .await
        .expect("child count")
        .get(0);
    assert_eq!(releases, 1);
    assert_eq!(typed, 1);
    assert_eq!(inspected, 1);

    set_writer_token(None);
}
