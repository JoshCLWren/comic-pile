use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn historical_note_edit_cannot_activate_or_hide_a_prerequisite() {
    let ctx = setup("historical-note").await;
    let fx = seed_small(&ctx).await;
    let conn = ctx.state.pool.get().await.unwrap();
    let edge: i32 = conn
        .query_one(
            "INSERT INTO dependencies (source_issue_id,target_issue_id,origin,note,created_at)
         VALUES ($1,$2,NULL,'cbl-order: old inferred wait',NOW()) RETURNING id",
            &[&fx.issue_b, &fx.issue_a],
        )
        .await
        .unwrap()
        .get(0);
    let path = format!("/api/v2/dependencies/{edge}");
    let (other_token, other_csrf, _) = foreign_user(&ctx).await;
    let (status, denied) = send(
        &ctx.state,
        authed(
            "PATCH",
            &path,
            &other_token,
            &other_csrf,
            Some(json!({"note":null})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{denied}");
    let graph = get_graph(&ctx).await;
    assert_eq!(graph["status"], "ok", "{graph}");
    let (status, rejected) = send(
        &ctx.state,
        authed(
            "PATCH",
            &path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"note":null})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let note: String = conn
        .query_one("SELECT note FROM dependencies WHERE id=$1", &[&edge])
        .await
        .unwrap()
        .get(0);
    assert_eq!(note, "cbl-order: old inferred wait");
    assert_eq!(get_graph(&ctx).await, graph);

    // An ordinary edit that preserves the legacy classification can still save.
    let (status, edited) = send(
        &ctx.state,
        authed(
            "PATCH",
            &path,
            &ctx.token,
            &ctx.csrf,
            Some(json!({"note":"cbl-order: clarified inferred wait"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    let enforced: i32 = conn
        .query_one(
            "INSERT INTO dependencies (source_issue_id,target_issue_id,origin,note,created_at)
         VALUES ($1,$2,NULL,'historical prerequisite',NOW()) RETURNING id",
            &[&fx.issue_a, &fx.issue_b],
        )
        .await
        .unwrap()
        .get(0);
    let graph = get_graph(&ctx).await;
    let (status, rejected) = send(
        &ctx.state,
        authed(
            "PATCH",
            &format!("/api/v2/dependencies/{enforced}"),
            &ctx.token,
            &ctx.csrf,
            Some(json!({"note":"canonical:rule: not an authored decision"})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{rejected}");
    let note: String = conn
        .query_one("SELECT note FROM dependencies WHERE id=$1", &[&enforced])
        .await
        .unwrap()
        .get(0);
    assert_eq!(note, "historical prerequisite");
    assert_eq!(get_graph(&ctx).await, graph);
}

async fn get_graph(ctx: &Ctx) -> serde_json::Value {
    let (status, graph) = send(
        &ctx.state,
        authed("GET", "/api/v2/reading-graph", &ctx.token, &ctx.csrf, None),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{graph}");
    graph
}

#[tokio::test(flavor = "multi_thread")]
async fn graph_repair_can_remove_one_cycle_without_touching_an_unrelated_cycle() {
    let ctx = setup("partial-graph-repair").await;
    let mut issues = vec![];
    for position in 1..=4 {
        let thread = insert_thread(
            &ctx,
            ctx.user_id,
            &format!("Repair {position}"),
            "active",
            position,
        )
        .await;
        issues.push(insert_issue(&ctx, thread, 1, "unread").await);
    }
    let [a, b, c, d] = issues[..] else {
        panic!("expected four fixture issues")
    };
    for (source, target) in [(a, b), (b, a), (c, d), (d, c)] {
        insert_prerequisite(&ctx, source, target).await;
    }
    let conn = ctx.state.pool.get().await.unwrap();
    let edge: i32 = conn
        .query_one(
            "SELECT id FROM dependencies WHERE source_issue_id=$1 AND target_issue_id=$2",
            &[&b, &a],
        )
        .await
        .unwrap()
        .get(0);
    drop(conn);
    let graph = get_graph(&ctx).await;
    assert_eq!(graph["cyclic_issue_ids"], json!([a, b, c, d]), "{graph}");
    let (status, repaired) = send(
        &ctx.state,
        authed(
            "POST",
            "/api/v2/reading-graph/repairs",
            &ctx.token,
            &ctx.csrf,
            Some(json!({"action":"delete_prerequisite","prerequisite_id":edge,"confirm":true})),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{repaired}");
    assert_eq!(repaired["applied"], true, "{repaired}");
    assert_eq!(
        repaired["graph"]["cyclic_issue_ids"],
        json!([c, d]),
        "{repaired}"
    );
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT count(*) FROM events WHERE type='reading_graph_repair'",
            &[]
        )
        .await,
        1
    );
    assert_eq!(
        scalar_i64(&ctx, "SELECT count(*) FROM dependencies", &[]).await,
        3
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn comicvine_remap_and_remove_cannot_unhide_conflicting_orders() {
    let ctx = setup("identity-exclusion-cycle").await;
    {
        let conn = ctx.state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE users SET is_admin = true, can_edit_comicvine = true WHERE id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap();
    }
    let fx = seed_small(&ctx).await;
    let read = insert_issue(&ctx, fx.thread_a, 2, "read").await;
    let reverse = insert_list(&ctx, ctx.user_id, "Reverse of the small list", "strict").await;
    insert_entry(&ctx, reverse, fx.issue_b, 1, false, "none").await;
    insert_entry(&ctx, reverse, fx.issue_a, 2, false, "none").await;
    let conn = ctx.state.pool.get().await.unwrap();
    let identity: i32 = conn.query_one(
        "INSERT INTO external_identities (provider,entity_type,external_id,metadata_json,created_at,updated_at)
         VALUES ('comicvine','issue','812361','{\"volume_id\":\"4050-81236\"}'::json,NOW(),NOW())
         RETURNING id",&[],
    ).await.unwrap().get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
          (issue_id,external_identity_id,status,evidence_source,evidence_json,created_at,updated_at)
         VALUES ($1,$2,'confirmed','test','{}'::json,NOW(),NOW())",
        &[&fx.issue_b, &identity],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (user_id,provider,external_volume_id,created_at)
         VALUES ($1,'comicvine','81236',NOW())",
        &[&ctx.user_id],
    )
    .await
    .unwrap();
    let snapshot = "SELECT jsonb_build_array(
        (SELECT jsonb_agg(to_jsonb(i) ORDER BY id) FROM external_identities i),
        (SELECT jsonb_agg(to_jsonb(m) ORDER BY id) FROM issue_external_identity_mappings m),
        (SELECT jsonb_agg(to_jsonb(x) ORDER BY id) FROM collection_exclusions x)
    )::text";
    let before: String = conn.query_one(snapshot, &[]).await.unwrap().get(0);
    drop(conn);
    let graph = get_graph(&ctx).await;
    assert_eq!(graph["status"], "ok", "{graph}");
    let history = issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b, read]).await;
    let path = format!("/api/v2/comicvine/issues/{}/identity", fx.issue_b);
    for (method, uri, payload) in [
        ("DELETE", path.clone(), None),
        (
            "POST",
            format!("{path}:replace"),
            Some(json!({"comicvine_issue_id":812362})),
        ),
    ] {
        let (status, refused) = send(
            &ctx.state,
            authed(method, &uri, &ctx.token, &ctx.csrf, payload),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        let detail = refused["detail"].as_str().unwrap();
        assert!(
            detail.contains("Small list") && detail.contains("Reverse of the small list"),
            "{detail}"
        );
        let conn = ctx.state.pool.get().await.unwrap();
        let after: String = conn.query_one(snapshot, &[]).await.unwrap().get(0);
        drop(conn);
        assert_eq!(
            after, before,
            "a rejected identity edit changed mappings or exclusions"
        );
        assert_eq!(get_graph(&ctx).await, graph);
        assert_eq!(
            issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b, read]).await,
            history
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn identity_removal_without_a_new_cycle_keeps_seeded_order() {
    let ctx = setup("identity-exclusion-safe").await;
    {
        let conn = ctx.state.pool.get().await.unwrap();
        conn.execute(
            "UPDATE users SET is_admin = true, can_edit_comicvine = true WHERE id = $1",
            &[&ctx.user_id],
        )
        .await
        .unwrap();
    }
    let fx = seed_small(&ctx).await;
    let conn = ctx.state.pool.get().await.unwrap();
    let identity: i32 = conn
        .query_one(
            "INSERT INTO external_identities (provider,entity_type,external_id,metadata_json,created_at,updated_at)
             VALUES ('comicvine','issue','812361','{\"volume_id\":\"4050-81236\"}'::json,NOW(),NOW())
             RETURNING id",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    conn.execute(
        "INSERT INTO issue_external_identity_mappings
          (issue_id,external_identity_id,status,evidence_source,evidence_json,created_at,updated_at)
         VALUES ($1,$2,'confirmed','test','{}'::json,NOW(),NOW())",
        &[&fx.issue_b, &identity],
    )
    .await
    .unwrap();
    conn.execute(
        "INSERT INTO collection_exclusions (user_id,provider,external_volume_id,created_at)
         VALUES ($1,'comicvine','81236',NOW())",
        &[&ctx.user_id],
    )
    .await
    .unwrap();
    drop(conn);
    let entries_before = source_entry_rows(&ctx, fx.list_id).await;
    let history = issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b]).await;
    let (status, removed) = send(
        &ctx.state,
        authed(
            "DELETE",
            &format!("/api/v2/comicvine/issues/{}/identity", fx.issue_b),
            &ctx.token,
            &ctx.csrf,
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{removed}");
    assert_eq!(
        source_entry_rows(&ctx, fx.list_id).await,
        entries_before,
        "allowed identity removal must keep the strict list order"
    );
    assert_eq!(
        issue_history_rows(&ctx, &[fx.issue_a, fx.issue_b]).await,
        history
    );
    let graph = get_graph(&ctx).await;
    assert_eq!(graph["status"], "ok", "{graph}");
    assert_eq!(graph["cycles"], json!([]), "{graph}");
}
