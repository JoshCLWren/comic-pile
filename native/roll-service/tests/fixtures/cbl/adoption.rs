use super::*;

/// Public catalog fields only. Database identities are assigned locally.
#[tokio::test]
async fn green_lantern_source_adoption_preserves_issue_order() {
    check_source(234, false).await;
}

#[tokio::test]
async fn adoption_500() {
    check_source(500, false).await;
}

#[tokio::test]
async fn adoption_1000() {
    check_source(1000, false).await;
}

#[tokio::test]
async fn adoption_2000() {
    check_source(2000, false).await;
}

#[tokio::test]
async fn adoption_observes_concurrent_queue_insertion() {
    check_source(234, true).await;
}

async fn check_source(size: usize, concurrent: bool) {
    let (state, _db) = database().await;
    let (token, csrf) = register_and_login(&state, "cp-7109-order").await;
    let conn = db::checkout(&state).await.unwrap();
    let mut entries: Vec<Value> = serde_json::from_str(include_str!("source_231.json")).unwrap();
    assert_eq!(entries.len(), 234);
    for index in 234..size {
        let mut entry = entries[index % 234].clone();
        entry["position"] = json!(index + 1);
        entry["issue_number"] = json!((10000 + index).to_string());
        entry["issue_id"] = json!((90000000 + index).to_string());
        entries.push(entry);
    }
    let source = serde_json::to_string(&entries).unwrap();
    conn.batch_execute(&format!(
        "
        INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
        VALUES (7109, 'fixture', 'rev-7109', NOW(), NOW(), NOW());
        INSERT INTO cbl_source_lists
          (id, source_id, source_path, name, declared_issue_count, content_hash,
           revision_sha, active, created_at, updated_at)
        VALUES (231, 7109, 'DC/GL.cbl', 'Green Lantern by Geoff Johns', {size},
                'h-7109', 'rev-7109', TRUE, NOW(), NOW());
    "
    ))
    .await
    .unwrap();
    conn.execute("
        INSERT INTO external_identities
            (provider, entity_type, external_id, metadata_json, created_at, updated_at)
        SELECT DISTINCT 'comicvine', kind, ext, '{}'::jsonb, NOW(), NOW()
        FROM jsonb_array_elements($1::text::jsonb) e
        CROSS JOIN LATERAL (VALUES ('series', e->>'series_id'), ('issue', e->>'issue_id')) ids(kind,ext)
        ON CONFLICT DO NOTHING", &[&source]).await.unwrap();
    let inserted = conn
        .execute(
            "
        INSERT INTO cbl_source_entries
            (list_id, position, series_name, issue_number, volume_year, publication_year,
             external_issue_identity_id, external_series_identity_id, created_at)
        SELECT 231, (e->>'position')::int, e->>'series_name', e->>'issue_number',
               (e->>'volume_year')::int, (e->>'publication_year')::int, i.id, s.id, NOW()
        FROM jsonb_array_elements($1::text::jsonb) e
        JOIN external_identities i ON i.provider='comicvine' AND i.entity_type='issue'
            AND i.external_id=e->>'issue_id'
        JOIN external_identities s ON s.provider='comicvine' AND s.entity_type='series'
            AND s.external_id=e->>'series_id'",
            &[&source],
        )
        .await
        .unwrap();
    assert_eq!(inserted, size as u64);
    drop(conn);
    let start = std::time::Instant::now();
    let request = authed_json(
        &state,
        "POST",
        "/api/v2/reading-lists/231/adoption-commits",
        &token,
        &csrf,
        Some(
            json!({"entry_decisions": {}, "series_decisions": [], "series_overrides": [],
                    "content_hash": "h-7109", "revision_sha": "rev-7109"}),
        ),
    );
    let user = user_id_for(&state, "cp-7109-order").await;
    let (status, body) = if concurrent {
        let mut writer = db::checkout(&state).await.unwrap();
        let tx = writer.transaction().await.unwrap();
        tx.query_one("SELECT pg_advisory_xact_lock(699001,$1)", &[&user])
            .await
            .unwrap();
        let sibling = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let blocked: bool = tx
                        .query_one(
                            "SELECT EXISTS(
                        SELECT 1 FROM pg_locks WHERE locktype='advisory'
                        AND pg_backend_pid() = ANY(pg_blocking_pids(pid)) AND NOT granted
                    )",
                            &[],
                        )
                        .await
                        .unwrap()
                        .get(0);
                    if blocked {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("adoption must wait for the reader queue writer");
            tx.execute("INSERT INTO threads(user_id,title,issues_remaining,queue_position,status,created_at)
                        VALUES ($1,'Concurrent series',1,1,'active',NOW())", &[&user]).await.unwrap();
            tx.commit().await.unwrap();
        };
        tokio::join!(request, sibling).0
    } else {
        request.await
    };
    eprintln!(
        "source with {size} entries adoption took {:?}",
        start.elapsed()
    );
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let list_id = i32::try_from(body["custom_cbl_list_id"].as_i64().unwrap()).unwrap();
    let conn = db::checkout(&state).await.unwrap();
    let ranks: Vec<i32> = conn
        .query(
            "SELECT queue_position FROM threads WHERE user_id=$1 ORDER BY queue_position",
            &[&user],
        )
        .await
        .unwrap()
        .iter()
        .map(|r| r.get(0))
        .collect();
    assert_eq!(ranks, (1..=17 + i32::from(concurrent)).collect::<Vec<_>>());
    let actual: Vec<String> = conn
        .query(
            "
        SELECT i.external_id FROM custom_cbl_entries e
        JOIN issue_external_identity_mappings m ON m.issue_id=e.issue_id AND m.status='confirmed'
        JOIN external_identities i ON i.id=m.external_identity_id AND i.provider='comicvine'
        WHERE e.list_id=$1 ORDER BY e.position",
            &[&list_id],
        )
        .await
        .unwrap()
        .iter()
        .map(|row| row.get(0))
        .collect();

    let expected: Vec<_> = entries
        .iter()
        .map(|e| e["issue_id"].as_str().unwrap())
        .collect();
    assert_eq!(actual, expected);
}
