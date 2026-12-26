use super::*;

async fn page(
    state: &Arc<AppState>,
    token: &str,
    sort: &str,
    search: &str,
    cursor: Option<&str>,
    limit: u32,
) -> (StatusCode, Value) {
    // URL-safe opaque base64 keys can be sent without URI escaping.
    let cursor = cursor.map_or_else(String::new, |key| format!("&cursor={key}"));
    let uri = format!("/api/v2/creators?sort={sort}&search={search}&limit={limit}{cursor}");
    let req = Request::builder()
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = router(state.clone()).oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 64 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn every_creator_sort_pages_matching_rows_once() {
    let (state, token, _, owner, _guard) = setup_user("keyset").await;
    let conn = state.pool.get().await.unwrap();
    // Same display name and different IDs/averages exercise the exact
    // tie-break and the average cursor's use of its last SQL row.
    for (n, creator, name, ratings) in [
        (1, 100_i64, "Twin", vec![4.0, 4.5]),
        (2, 101_i64, "Twin", vec![3.0, 3.5]),
        (3, 102_i64, "Twin", vec![4.0, 4.5]),
        (4, 103_i64, "Other", vec![5.0]),
    ] {
        let title = format!("Series {n}");
        let thread: i32 = conn
            .query_one(
                "INSERT INTO threads(title, issues_remaining, queue_position, status, user_id)
             VALUES($1,0,1,'active',$2) RETURNING id",
                &[&title, &owner],
            )
            .await
            .unwrap()
            .get(0);
        for (position, rating) in ratings.into_iter().enumerate() {
            let position = position as i32 + 1;
            let issue: i32 = conn
                .query_one(
                    "INSERT INTO issues(thread_id, issue_number, status, created_at, position)
                 VALUES($1,$2,'read',now(),$3) RETURNING id",
                    &[&thread, &position.to_string(), &position],
                )
                .await
                .unwrap()
                .get(0);
            let external_id = format!("{}{}", 921000 + n, position);
            let metadata = json!({"creator_credits":[{"id":creator,"name":name,"role":"writer"}]});
            let identity: i32 = conn.query_one(
                "INSERT INTO external_identities(provider,entity_type,external_id,metadata_json,created_at,updated_at)
                 VALUES('comicvine','issue',$1,$2,now(),now()) RETURNING id",
                &[&external_id,&metadata],
            ).await.unwrap().get(0);
            conn.execute(
                "INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,created_at,updated_at,evidence_json)
                 VALUES($1,$2,'confirmed',now(),now(),'{}'::json)", &[&issue,&identity],
            ).await.unwrap();
            conn.execute(
                "INSERT INTO events(type,timestamp,thread_id,issue_id,rating,user_id)
                 VALUES('rate',now(),$1,$2,$3,$4)",
                &[&thread, &issue, &rating, &owner],
            )
            .await
            .unwrap();
        }
    }
    drop(conn);
    for sort in ["name", "ratings_count", "average_rating"] {
        let (status, expected) = page(&state, &token, sort, "Twin", None, 50).await;
        assert_eq!(status, StatusCode::OK, "{expected:?}");
        assert_eq!(expected["total"], 3);
        let mut listed = Vec::new();
        let mut cursor = None;
        for index in 0..3 {
            let (status, found) = page(&state, &token, sort, "Twin", cursor.as_deref(), 1).await;
            assert_eq!(status, StatusCode::OK, "{sort}: {found:?}");
            assert_eq!(found["total"], 3);
            assert_eq!(found["items"].as_array().unwrap().len(), 1);
            listed.push(found["items"][0].clone());
            cursor = found["next_cursor"].as_str().map(str::to_owned);
            assert_eq!(cursor.is_some(), index < 2);
        }
        assert_eq!(listed, *expected["items"].as_array().unwrap());
    }
    let (_, first) = page(&state, &token, "name", "Twin", None, 1).await;
    let (status, _) = page(
        &state,
        &token,
        "average_rating",
        "Twin",
        first["next_cursor"].as_str(),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = page(
        &state,
        &token,
        "name",
        "Other",
        first["next_cursor"].as_str(),
        1,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn detail_and_series_opaque_cursors_preserve_all_collections() {
    let (state, token, csrf, owner, _guard) = setup_user("keyset-detail").await;
    let conn = state.pool.get().await.unwrap();
    let seeded = seed(&conn, owner).await;
    drop(conn);
    let path = "/api/v2/creators/creator:100";
    let (status, expected) = send(
        &state,
        get(&format!("{path}?limit=50&cursor="), &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{expected:?}");
    let keys = [
        "series_groups",
        "rated_issues",
        "read_unrated_issues",
        "upcoming_issues",
    ];
    let mut all: [Vec<Value>; 4] = std::array::from_fn(|_| Vec::new());
    let mut cursor = String::new();
    let mut complete = false;
    for _ in 0..10 {
        let (status, page) = send(
            &state,
            get(&format!("{path}?limit=1&cursor={cursor}"), &token, &csrf),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{page:?}");
        assert_eq!(page["summary"], expected["summary"]);
        for (rows, key) in all.iter_mut().zip(keys) {
            rows.extend(page[key].as_array().unwrap().iter().cloned());
        }
        let Some(next) = page["next_cursor"].as_str() else {
            complete = true;
            break;
        };
        cursor = next.to_owned();
    }
    assert!(complete, "detail must reach a terminal token");
    for (rows, key) in all.iter().zip(keys) {
        assert_eq!(rows, expected[key].as_array().unwrap(), "{key}");
    }
    let path = format!("{path}/series/thread:{}/issues", seeded.thread_a);
    let (_, expected) = send(
        &state,
        get(&format!("{path}?limit=50&cursor="), &token, &csrf),
    )
    .await;
    let (status, first) = send(
        &state,
        get(&format!("{path}?limit=1&cursor="), &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first:?}");
    let next = first["next_cursor"].as_str().expect("series continuation");
    let (status, second) = send(
        &state,
        get(&format!("{path}?limit=1&cursor={next}"), &token, &csrf),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{second:?}");
    assert_eq!(
        vec![first["issues"][0].clone(), second["issues"][0].clone()],
        *expected["issues"].as_array().unwrap()
    );
    assert!(second["next_cursor"].is_null());
    // Older deployed clients still get numeric tokens when cursor is omitted.
    let (_, legacy) = send(&state, get(&format!("{path}?limit=1"), &token, &csrf)).await;
    assert_eq!(legacy["next_cursor"], "1");
}
