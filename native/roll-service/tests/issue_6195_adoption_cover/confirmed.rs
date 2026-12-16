use super::*;

#[tokio::test]
async fn confirmed_ids_fill_after_receipt_and_on_queue_recovery() {
    let _provider_env = PROVIDER_ENV_LOCK.lock().await;
    let previous_key = std::env::var("COMICVINE_API_KEY").ok();
    std::env::set_var("COMICVINE_API_KEY", "TESTKEY123");
    let (state, token, csrf, _guard) = setup().await;
    let fake = state.recording_fake().unwrap();
    for (index, request) in [
        Request::post("/api/v2/reading-lists/6195/adoption-commits")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", &csrf)
            .header(header::COOKIE, format!("csrf_token={csrf}"))
            .body(Body::from(
                json!({
                    "entry_decisions": {}, "series_decisions": [], "series_overrides": [],
                    "content_hash":"h-6195", "revision_sha":"rev-6195",
                    "idempotency_key":"automatic-6195-adoption"
                })
                .to_string(),
            ))
            .unwrap(),
        Request::get("/api/v2/threads").body(Body::empty()).unwrap(),
    ]
    .into_iter()
    .enumerate()
    {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut request = request;
        request.headers_mut().insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        request
            .extensions_mut()
            .insert(comicpile_roll_service::auth::BackgroundTasks::new(
                move |task| tx.send(task).unwrap(),
            ));
        let (status, body) = send(&state, request).await;
        assert!(status.is_success(), "{status} {body}");
        assert_eq!(fake.calls().len(), index);
        if index == 1 {
            assert_eq!(
                body["threads"][0]["comicvine_mapping"]["status"], "fully_mapped",
                "{body}"
            );
        }
        let task = rx.try_recv().expect("registered post-response repair");
        if index == 0 {
            fake.push_ok(
                StatusCode::OK,
                HeaderMap::new(),
                Bytes::from(
                    json!({
                        "status_code":1,"results":[
                            {"id":9999,"image":{"original_url":"https://example.test/wrong"}},
                            {"id":6195,"issue_number":"1","volume":{"id":77,"name":"Supreme"},
                             "image":{"original_url":COVER}}
                        ]
                    })
                    .to_string(),
                ),
            );
        }
        task.await;
        assert_eq!(fake.calls().len(), 1, "Queue reuses the cached batch");
        assert!(fake.calls()[0].path.contains("filter=id:6195"));
        let conn = state.pool.get().await.unwrap();
        let meta: Value = conn
            .query_one(
                "SELECT metadata_json::jsonb FROM external_identities WHERE id=6195",
                &[],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(meta["primary_image"], COVER, "{meta}");
        assert_eq!(meta["volume_name"], "Supreme");
        assert_eq!(meta["issue_number"], "1");
        if index == 0 {
            conn.execute(
                "UPDATE external_identities SET metadata_json='{}' WHERE id=6195",
                &[],
            )
            .await
            .unwrap();
        }
    }
    match previous_key {
        Some(value) => std::env::set_var("COMICVINE_API_KEY", value),
        None => std::env::remove_var("COMICVINE_API_KEY"),
    }
}
