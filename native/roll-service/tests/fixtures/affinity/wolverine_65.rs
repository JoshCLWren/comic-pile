use super::*;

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
